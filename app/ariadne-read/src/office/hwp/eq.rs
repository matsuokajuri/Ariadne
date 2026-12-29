//! Hangul 的公式：一行文字写成的命令（`{a+b} over 2`、`sqrt {x}`），换成 Word 的公式。

use super::super::xml::escape;

/// 命令和它写出来的字。希腊字母另算。
const SIGNS: &str = "\
PLUSMINUS ± MINUSPLUS ∓ +- ± -+ ∓ TIMES × DIV ÷ DIVIDE ÷ CDOT ⋅ AST ∗ STAR ⋆ CIRC ∘ BULLET • \
LEQ ≤ LE ≤ GEQ ≥ GE ≥ <= ≤ >= ≥ != ≠ NEQ ≠ NE ≠ << ≪ >> ≫ <<< ⋘ >>> ⋙ == ≡ EQUIV ≡ APPROX ≈ \
SIM ∼ SIMEQ ≃ CONG ≅ DOTEQ ≐ ASYMP ≍ PROPTO ∝ PREC ≺ SUCC ≻ \
IN ∈ NOTIN ∉ OWNS ∋ NI ∋ SUBSET ⊂ SUPERSET ⊃ SUPSET ⊃ SUBSETEQ ⊆ SUPSETEQ ⊇ SQSUBSET ⊏ SQSUPSET ⊐ \
SQSUBSETEQ ⊑ SQSUPSETEQ ⊒ CAP ∩ CUP ∪ SMALLINTER ∩ SMALLUNION ∪ SQCAP ⊓ SQCUP ⊔ UPLUS ⊎ \
WEDGE ∧ VEE ∨ LAND ∧ LOR ∨ LNOT ¬ OPLUS ⊕ OMINUS ⊖ OTIMES ⊗ ODOT ⊙ OSLASH ⊘ ODIV ⨸ \
INF ∞ INFTY ∞ INFINITY ∞ PARTIAL ∂ ROUND ∂ NABLA ∇ LAPLACE ℒ FORALL ∀ EXIST ∃ EXISTS ∃ EMPTYSET ∅ \
THEREFORE ∴ BECAUSE ∵ IDENTICAL ∷ ANGLE ∠ MSANGLE ∡ SANGLE ∢ RTANGLE ⊾ TRIANGLE △ TRIANGLED ▽ \
BOT ⊥ TOP ⊤ PERP ⊥ PARALLEL ∥ MID ∣ VDASH ⊢ DASHV ⊣ MODELS ⊨ DIAMOND ⋄ LOZENGE ◊ SQUARE □ \
LARROW ← RARROW → LRARROW ↔ UPARROW ↑ DOWNARROW ↓ UDARROW ↕ LEFTARROW ← RIGHTARROW → \
NWARROW ↖ SEARROW ↘ NEARROW ↗ SWARROW ↙ HOOKLEFT ↩ HOOKRIGHT ↪ MAPSTO ↦ -> → <- ← <-> ↔ \
CDOTS ⋯ LDOTS … VDOTS ⋮ DDOTS ⋱ DAGGER † DDAGGER ‡ PRIME ′ DEG ° DEGREE ° \
HBAR ℏ HSLASH ℏ ALEPH ℵ ELL ℓ LITER ℓ WP ℘ IMATH ı JMATH ȷ REIMAGE ℜ IMAG ℑ ANGSTROM Å MHO ℧ OHM Ω \
CENTIGRADE ℃ FAHRENHEIT ℉ COPYRIGHT © WON ₩ LCEIL ⌈ RCEIL ⌉ LFLOOR ⌊ RFLOOR ⌋ LANGLE ⟨ RANGLE ⟩ \
LBRACE { RBRACE } VERT | DVERT ‖ LSLANT ╱ RSLANT ╲ ISO ⋍ BIGCIRC ○ PLUS + MINUS -";

const GREEK: &str = "\
ALPHA α Α BETA β Β GAMMA γ Γ DELTA δ Δ EPSILON ε Ε ZETA ζ Ζ ETA η Η THETA θ Θ IOTA ι Ι KAPPA κ Κ \
LAMBDA λ Λ MU μ Μ NU ν Ν XI ξ Ξ OMICRON ο Ο PI π Π RHO ρ Ρ SIGMA σ Σ TAU τ Τ UPSILON υ Υ PHI φ Φ \
CHI χ Χ PSI ψ Ψ OMEGA ω Ω VARTHETA ϑ ϑ VARPI ϖ ϖ VARSIGMA ς ς VARUPSILON ϒ ϒ VARPHI ϕ ϕ \
VAREPSILON ϵ ϵ VARRHO ϱ ϱ";

/// 写成直立的名字。
const NAMES: &str = " sin cos tan cot sec csc cosec arcsin arccos arctan sinh cosh tanh coth sech csch \
log ln lg exp max min det gcd lcm deg dim ker hom mod Pr arg arc sgn tr rank glb lub ";

/// 可以带上下限的大符号。
fn big(w: &str) -> Option<(char, bool)> {
    Some(match w {
        "SUM" => ('∑', true),
        "PROD" => ('∏', true),
        "COPROD" | "AMALG" => ('∐', true),
        "INT" | "SMALLINT" => ('∫', false),
        "DINT" => ('∬', false),
        "TINT" => ('∭', false),
        "OINT" | "SMALLOINT" => ('∮', false),
        "ODINT" => ('∯', false),
        "OTINT" => ('∰', false),
        "INTER" | "BIGCAP" => ('⋂', true),
        "UNION" | "BIGCUP" => ('⋃', true),
        "BIGSQCUP" => ('⨆', true),
        "BIGUPLUS" => ('⨄', true),
        "BIGOPLUS" => ('⨁', true),
        "BIGOTIMES" => ('⨂', true),
        "BIGODOT" => ('⨀', true),
        "BIGVEE" => ('⋁', true),
        "BIGWEDGE" => ('⋀', true),
        _ => return None,
    })
}

/// 顶上、底下加的记号。
fn accent(w: &str) -> Option<&'static str> {
    Some(match w {
        "VEC" => "\u{20D7}",
        "HAT" | "WIDEHAT" => "\u{302}",
        "TILDE" | "WIDETILDE" => "\u{303}",
        "DOT" => "\u{307}",
        "DDOT" => "\u{308}",
        "CHECK" => "\u{30C}",
        "ACUTE" => "\u{301}",
        "GRAVE" => "\u{300}",
        "ARCH" => "\u{311}",
        "BAR" => "\u{305}",
        "DYAD" => "\u{20E1}",
        _ => return None,
    })
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Word(String),
    Number(String),
    /// 引号里的，照原样写。
    Plain(String),
    Sign(String),
    Open,
    Close,
    Up,
    Down,
    And,
    Row,
    Space(&'static str),
}

fn cut(s: &str) -> Vec<Tok> {
    let v: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < v.len() {
        let c = v[i];
        let run = |f: &dyn Fn(char) -> bool| v[i..].iter().take_while(|c| f(**c)).count();
        match c {
            '{' => out.push(Tok::Open),
            '}' => out.push(Tok::Close),
            '^' => out.push(Tok::Up),
            '_' => out.push(Tok::Down),
            '&' => out.push(Tok::And),
            '#' => out.push(Tok::Row),
            '~' => out.push(Tok::Space("\u{2005}")),
            '`' => out.push(Tok::Space("\u{200A}")),
            '"' => {
                let n = v[i + 1..].iter().take_while(|c| **c != '"').count();
                out.push(Tok::Plain(v[i + 1..i + 1 + n].iter().collect()));
                i += n + 1;
            }
            c if c.is_ascii_alphabetic() => {
                let n = run(&|c| c.is_ascii_alphabetic());
                out.push(Tok::Word(v[i..i + n].iter().collect()));
                i += n - 1;
            }
            c if c.is_ascii_digit() => {
                let n = run(&|c| c.is_ascii_digit() || matches!(c, '.' | ','));
                // 末尾的逗号、句点不是数字的。
                let n = n - v[i..i + n]
                    .iter()
                    .rev()
                    .take_while(|c| !c.is_ascii_digit())
                    .count();
                out.push(Tok::Number(v[i..i + n].iter().collect()));
                i += n - 1;
            }
            c if c.is_whitespace() => {}
            '+' | '-' | '<' | '>' | '=' | '!' => {
                let n = run(&|c| matches!(c, '+' | '-' | '<' | '>' | '=' | '!')).min(3);
                let pick = (1..=n).rev().find_map(|n| {
                    let s: String = v[i..i + n].iter().collect();
                    sign(&s).map(|t| (n, t)).or((n == 1).then_some((1, s)))
                });
                if let Some((n, s)) = pick {
                    out.push(Tok::Sign(s));
                    i += n - 1;
                }
            }
            c => out.push(Tok::Sign(c.to_string())),
        }
        i += 1;
    }
    out
}

fn sign(w: &str) -> Option<String> {
    let mut it = SIGNS.split_whitespace();
    while let (Some(k), Some(v)) = (it.next(), it.next()) {
        if k == w {
            return Some(v.to_owned());
        }
    }
    None
}

/// 大写的命令名写出大写的希腊字母。
fn greek(w: &str) -> Option<String> {
    let up = w.to_ascii_uppercase();
    let mut it = GREEK.split_whitespace();
    while let (Some(k), Some(a), Some(b)) = (it.next(), it.next(), it.next()) {
        if k == up {
            let big = w == up || w.starts_with(|c: char| c.is_ascii_uppercase());
            return Some(if big { b } else { a }.to_owned());
        }
    }
    None
}

#[derive(Clone, Copy, PartialEq)]
enum Way {
    Italic,
    Roman,
    Bold,
    Both,
}

struct Parser {
    t: Vec<Tok>,
    at: usize,
    way: Way,
    deep: usize,
}

fn run(s: &str, way: Way) -> String {
    let sty = match way {
        Way::Italic => "i",
        Way::Roman => "p",
        Way::Bold => "b",
        Way::Both => "bi",
    };
    format!("<r><rPr><sty val=\"{sty}\"/></rPr><t>{}</t></r>", escape(s))
}

fn plain(s: &str) -> String {
    format!(
        "<r><rPr><nor/><sty val=\"p\"/></rPr><t>{}</t></r>",
        escape(s)
    )
}

/// 换成 Word 公式里的元素；多行的写成一叠。
pub fn convert(script: &str) -> String {
    let mut p = Parser {
        t: cut(script),
        at: 0,
        way: Way::Italic,
        deep: 0,
    };
    let mut rows = Vec::new();
    loop {
        rows.push(p.cells().join(&run("&", Way::Roman)));
        match p.t.get(p.at) {
            Some(Tok::Row) => p.at += 1,
            // 多出来的右括号，跳过去接着读。
            Some(_) => {
                p.at += 1;
                if p.at >= p.t.len() {
                    break;
                }
            }
            None => break,
        }
    }
    if rows.len() == 1 {
        return rows.concat();
    }
    let rows: String = rows.iter().map(|r| format!("<e>{r}</e>")).collect();
    format!("<eqArr>{rows}</eqArr>")
}

impl Parser {
    fn is(&self, w: &str) -> bool {
        matches!(self.t.get(self.at), Some(Tok::Word(x)) if x.eq_ignore_ascii_case(w))
    }

    /// 一行，按 `&` 分开。
    fn cells(&mut self) -> Vec<String> {
        let mut out = vec![self.list()];
        while self.t.get(self.at) == Some(&Tok::And) {
            self.at += 1;
            out.push(self.list());
        }
        out
    }

    /// 一串，到右括号、换行、`&` 或者 `right` 为止。
    fn list(&mut self) -> String {
        let mut out: Vec<String> = Vec::new();
        while let Some(t) = self.t.get(self.at) {
            match t {
                Tok::Close | Tok::And | Tok::Row => break,
                Tok::Word(w) if w.eq_ignore_ascii_case("right") => break,
                Tok::Word(w)
                    if ["over", "atop", "choose"]
                        .iter()
                        .any(|o| w.eq_ignore_ascii_case(o)) =>
                {
                    let kind = w.to_ascii_lowercase();
                    self.at += 1;
                    let (a, b) = (out.pop().unwrap_or_default(), self.item());
                    let bar = if kind == "over" { "bar" } else { "noBar" };
                    let f = format!(
                        "<f><fPr><type val=\"{bar}\"/></fPr><num>{a}</num><den>{b}</den></f>"
                    );
                    out.push(if kind == "choose" {
                        fence("(", ")", &f)
                    } else {
                        f
                    });
                }
                _ => {
                    let s = self.item();
                    if !s.is_empty() {
                        out.push(s);
                    }
                }
            }
        }
        out.concat()
    }

    /// 上下标，先写哪个都行：下、上。
    fn scripts(&mut self) -> (Option<String>, Option<String>) {
        let (mut low, mut high) = (None, None);
        loop {
            let up = match self.t.get(self.at) {
                Some(Tok::Up) => true,
                Some(Tok::Down) => false,
                Some(Tok::Word(w)) if w.eq_ignore_ascii_case("sup") => true,
                Some(Tok::Word(w)) if w.eq_ignore_ascii_case("sub") => false,
                _ => break,
            };
            let slot = if up { &high } else { &low };
            if slot.is_some() {
                break;
            }
            self.at += 1;
            let way = self.way;
            let v = Some(self.one());
            self.way = way;
            if up {
                high = v;
            } else {
                low = v;
            }
        }
        (low, high)
    }

    /// 一个东西，连着它的上下标。
    fn item(&mut self) -> String {
        if let Some(Tok::Word(w)) = self.t.get(self.at) {
            let up = w.to_ascii_uppercase();
            // 大写的 `INT` 是大号的，小写的在行里；写出来一样。
            if let Some((c, stacked)) = big(&up) {
                self.at += 1;
                let (low, high) = self.scripts();
                let place = if stacked { "undOvr" } else { "subSup" };
                let hide = |n: &str, v: &Option<String>| match v {
                    Some(_) => String::new(),
                    None => format!("<{n}Hide val=\"1\"/>"),
                };
                return format!(
                    "<nary><naryPr><chr val=\"{c}\"/><limLoc val=\"{place}\"/>{}{}</naryPr><sub>{}</sub><sup>{}</sup><e/></nary>",
                    hide("sub", &low),
                    hide("sup", &high),
                    low.unwrap_or_default(),
                    high.unwrap_or_default()
                );
            }
            if up == "LIM" || matches!(up.as_str(), "LIMSUP" | "LIMINF") {
                let name = w.clone();
                self.at += 1;
                let (low, _) = self.scripts();
                let name = run(&name, Way::Roman);
                return match low {
                    Some(l) => format!("<limLow><e>{name}</e><lim>{l}</lim></limLow>"),
                    None => name,
                };
            }
        }
        let base = self.one();
        match self.scripts() {
            (None, None) => base,
            (Some(l), None) => format!("<sSub><e>{base}</e><sub>{l}</sub></sSub>"),
            (None, Some(h)) => format!("<sSup><e>{base}</e><sup>{h}</sup></sSup>"),
            (Some(l), Some(h)) => {
                format!("<sSubSup><e>{base}</e><sub>{l}</sub><sup>{h}</sup></sSubSup>")
            }
        }
    }

    /// 一个东西，不带上下标。套得太深的不往下读。
    fn one(&mut self) -> String {
        if self.deep > 60 {
            self.at += 1;
            return String::new();
        }
        self.deep += 1;
        let out = self.single();
        self.deep -= 1;
        out
    }

    fn single(&mut self) -> String {
        let Some(t) = self.t.get(self.at).cloned() else {
            return String::new();
        };
        if matches!(t, Tok::Close | Tok::And | Tok::Row) {
            return String::new();
        }
        self.at += 1;
        match t {
            Tok::Open => {
                let way = self.way;
                let mut rows = vec![self.cells().concat()];
                while self.t.get(self.at) == Some(&Tok::Row) {
                    self.at += 1;
                    rows.push(self.cells().concat());
                }
                if self.t.get(self.at) == Some(&Tok::Close) {
                    self.at += 1;
                }
                self.way = way;
                if rows.len() == 1 {
                    return rows.concat();
                }
                let v: String = rows.iter().map(|r| format!("<e>{r}</e>")).collect();
                format!("<eqArr>{v}</eqArr>")
            }
            Tok::Number(n) => run(
                &n,
                if matches!(self.way, Way::Bold | Way::Both) {
                    Way::Bold
                } else {
                    Way::Roman
                },
            ),
            Tok::Plain(s) => plain(&s),
            Tok::Space(s) => run(s, Way::Roman),
            Tok::Sign(s) => run(&s, Way::Roman),
            Tok::Up | Tok::Down => String::new(),
            Tok::Word(w) => self.word(&w),
            Tok::Close | Tok::And | Tok::Row => String::new(),
        }
    }

    /// 大括号里按行按列排的。
    fn grid(&mut self) -> Vec<Vec<String>> {
        if self.t.get(self.at) != Some(&Tok::Open) {
            return vec![vec![self.item()]];
        }
        self.at += 1;
        let way = self.way;
        let mut rows = vec![self.cells()];
        while self.t.get(self.at) == Some(&Tok::Row) {
            self.at += 1;
            rows.push(self.cells());
        }
        if self.t.get(self.at) == Some(&Tok::Close) {
            self.at += 1;
        }
        self.way = way;
        rows
    }

    fn table(&mut self, side: &str) -> String {
        let rows = self.grid();
        let n = rows.iter().map(Vec::len).max().unwrap_or(1);
        let body: String = rows
            .iter()
            .map(|r| {
                let v: String = (0..n)
                    .map(|i| format!("<e>{}</e>", r.get(i).map_or("", String::as_str)))
                    .collect();
                format!("<mr>{v}</mr>")
            })
            .collect();
        format!(
            "<m><mPr><mcs><mc><mcPr><count val=\"{n}\"/><mcJc val=\"{side}\"/></mcPr></mc></mcs></mPr>{body}</m>"
        )
    }

    fn word(&mut self, w: &str) -> String {
        let up = w.to_ascii_uppercase();
        if let Some(a) = accent(&up) {
            let e = self.one();
            return format!("<acc><accPr><chr val=\"{a}\"/></accPr><e>{e}</e></acc>");
        }
        match up.as_str() {
            "RM" => self.way = Way::Roman,
            "IT" => self.way = Way::Italic,
            "BOLD" => self.way = Way::Bold,
            "RMBOLD" | "BOLDRM" => self.way = Way::Bold,
            "ITBOLD" | "BOLDIT" => self.way = Way::Both,
            // 单独出现的，没有意思。
            "RIGHT" | "OF" | "NULL" | "BIGG" => {}
            "SIZE" => {
                self.one();
            }
            "COLOR" => {
                self.one();
                return self.one();
            }
            "SQRT" => {
                let e = self.one();
                if self.is("of") {
                    self.at += 1;
                    let x = self.one();
                    return format!("<rad><radPr/><deg>{e}</deg><e>{x}</e></rad>");
                }
                return format!("<rad><radPr><degHide val=\"1\"/></radPr><deg/><e>{e}</e></rad>");
            }
            "ROOT" => {
                let n = self.one();
                if self.is("of") {
                    self.at += 1;
                }
                let x = self.one();
                return format!("<rad><radPr/><deg>{n}</deg><e>{x}</e></rad>");
            }
            "LEFT" => {
                let a = self.fence();
                let inner = self.list();
                let b = if self.is("right") {
                    self.at += 1;
                    self.fence()
                } else {
                    String::new()
                };
                return fence(&a, &b, &inner);
            }
            "MATRIX" => return self.table("center"),
            "PMATRIX" => {
                let t = self.table("center");
                return fence("(", ")", &t);
            }
            "BMATRIX" => {
                let t = self.table("center");
                return fence("[", "]", &t);
            }
            "DMATRIX" => {
                let t = self.table("center");
                return fence("|", "|", &t);
            }
            "CASES" => {
                let t = self.table("left");
                return fence("{", "", &t);
            }
            "PILE" | "CPILE" => return self.table("center"),
            "LPILE" => return self.table("left"),
            "RPILE" => return self.table("right"),
            "EQALIGN" => {
                let rows: String = self
                    .grid()
                    .iter()
                    .map(|r| format!("<e>{}</e>", r.join(&run("&", Way::Roman))))
                    .collect();
                return format!("<eqArr>{rows}</eqArr>");
            }
            "BINOM" => {
                let (a, b) = (self.one(), self.one());
                let f =
                    format!("<f><fPr><type val=\"noBar\"/></fPr><num>{a}</num><den>{b}</den></f>");
                return fence("(", ")", &f);
            }
            "UNDER" | "UNDERLINE" => {
                let e = self.one();
                return format!("<bar><barPr><pos val=\"bot\"/></barPr><e>{e}</e></bar>");
            }
            "OVERLINE" => {
                let e = self.one();
                return format!("<bar><barPr><pos val=\"top\"/></barPr><e>{e}</e></bar>");
            }
            "OVERBRACE" | "UNDERBRACE" => {
                let top = up == "OVERBRACE";
                let (e, note) = (self.one(), self.one());
                let (c, pos, tag) = if top {
                    ("⏞", "top", "limUpp")
                } else {
                    ("⏟", "bot", "limLow")
                };
                return format!(
                    "<{tag}><e><groupChr><groupChrPr><chr val=\"{c}\"/><pos val=\"{pos}\"/></groupChrPr><e>{e}</e></groupChr></e><lim>{note}</lim></{tag}>"
                );
            }
            // 箭头上下写着条件：`rel lrarrow {上} {下}`。
            "REL" => {
                let (c, a, b) = (self.one(), self.one(), self.one());
                return format!(
                    "<limLow><e><limUpp><e>{c}</e><lim>{a}</lim></limUpp></e><lim>{b}</lim></limLow>"
                );
            }
            "BUILDREL" => {
                let (c, a) = (self.one(), self.one());
                return format!("<limUpp><e>{c}</e><lim>{a}</lim></limUpp>");
            }
            "UNDEROVER" => {
                let c = self.one();
                let (a, b) = self.scripts();
                let (a, b) = (a.unwrap_or_default(), b.unwrap_or_default());
                return format!(
                    "<limLow><e><limUpp><e>{c}</e><lim>{b}</lim></limUpp></e><lim>{a}</lim></limLow>"
                );
            }
            "NOT" => {
                let e = self.one();
                return format!(
                    "<borderBox><borderBoxPr><hideTop val=\"1\"/><hideBot val=\"1\"/><hideLeft val=\"1\"/><hideRight val=\"1\"/><strikeBLTR val=\"1\"/></borderBoxPr><e>{e}</e></borderBox>"
                );
            }
            "BOX" => {
                let e = self.one();
                return format!("<borderBox><borderBoxPr/><e>{e}</e></borderBox>");
            }
            // 竖式：除数、商、被除数，再是一行行的余数。
            "LONGDIV" => {
                let (a, b, c) = (self.one(), self.one(), self.one());
                return format!(
                    "{a}<limUpp><e><bar><barPr><pos val=\"top\"/></barPr><e>{}{c}</e></bar></e><lim>{b}</lim></limUpp>",
                    run(")", Way::Roman)
                );
            }
            "LADDER" | "SLADDER" => return self.table("right"),
            _ => {
                if let Some(s) = greek(w) {
                    let way = match self.way {
                        Way::Italic if up == w => Way::Roman,
                        w => w,
                    };
                    return run(&s, way);
                }
                if let Some(s) = sign(&up) {
                    return run(&s, Way::Roman);
                }
                if NAMES.contains(&format!(" {w} "))
                    || NAMES.contains(&format!(" {} ", w.to_lowercase()))
                {
                    let after = matches!(self.t.get(self.at), Some(Tok::Word(_) | Tok::Number(_)));
                    let gap = if after {
                        run("\u{2009}", Way::Roman)
                    } else {
                        String::new()
                    };
                    return run(w, Way::Roman) + &gap;
                }
                return run(w, self.way);
            }
        }
        String::new()
    }

    /// `left`、`right` 后面的括号；点是没有。
    fn fence(&mut self) -> String {
        let Some(t) = self.t.get(self.at).cloned() else {
            return String::new();
        };
        self.at += 1;
        match t {
            Tok::Open => "{".into(),
            Tok::Close => "}".into(),
            Tok::Sign(s) if s == "." => String::new(),
            Tok::Sign(s) if s == "<" => "⟨".into(),
            Tok::Sign(s) if s == ">" => "⟩".into(),
            Tok::Sign(s) => s,
            Tok::Word(w) => sign(&w.to_ascii_uppercase()).unwrap_or_default(),
            _ => {
                self.at -= 1;
                String::new()
            }
        }
    }
}

fn fence(a: &str, b: &str, inner: &str) -> String {
    format!(
        "<d><dPr><begChr val=\"{}\"/><endChr val=\"{}\"/></dPr><e>{inner}</e></d>",
        escape(a),
        escape(b)
    )
}
