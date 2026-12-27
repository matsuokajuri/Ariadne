//! TeX formulas, as Markdown files hold them, to MathML: the mathematics of LaTeX and
//! `amsmath`, with `\newcommand`. A formula with anything not known here is not converted
//! at all ([`Tex::convert`] gives `None`), so none is shown with parts missing.

use std::collections::HashMap;

use specular_epub::html_escape as esc;

/// Nested past this, a formula is given up.
const MAX_DEPTH: usize = 60;
/// Macros replaced in one formula, and how long it may get.
const MAX_CALLS: usize = 2000;
const MAX_LEN: usize = 128 << 10;
const MAX_MACROS: usize = 2000;

/// Italic letters.
const LETTERS: &str = "alpha α beta β gamma γ delta δ epsilon ϵ varepsilon ε zeta ζ eta η \
theta θ vartheta ϑ iota ι kappa κ varkappa ϰ lambda λ mu μ nu ν xi ξ omicron ο pi π varpi ϖ \
rho ρ varrho ϱ sigma σ varsigma ς tau τ upsilon υ phi ϕ varphi φ chi χ psi ψ omega ω \
digamma ϝ ell ℓ imath ı jmath ȷ partial ∂";
/// Upright letters and signs.
const SIGNS: &str = "Gamma Γ Delta Δ Theta Θ Lambda Λ Xi Ξ Pi Π Sigma Σ Upsilon Υ Phi Φ \
Psi Ψ Omega Ω varGamma Γ varDelta Δ varTheta Θ varLambda Λ varXi Ξ varPi Π varSigma Σ \
varUpsilon Υ varPhi Φ varPsi Ψ varOmega Ω hbar ℏ hslash ℏ infty ∞ nabla ∇ forall ∀ exists ∃ \
nexists ∄ emptyset ∅ varnothing ∅ aleph ℵ beth ℶ gimel ℷ daleth ℸ Re ℜ Im ℑ wp ℘ angle ∠ \
measuredangle ∡ sphericalangle ∢ triangle △ square □ Box □ blacksquare ■ qed ■ lozenge ◊ \
Diamond ◇ blacklozenge ⧫ blacktriangle ▲ blacktriangledown ▼ triangledown ▽ diamondsuit ♢ \
clubsuit ♣ heartsuit ♡ spadesuit ♠ sharp ♯ flat ♭ natural ♮ top ⊤ bot ⊥ surd √ degree ° \
checkmark ✓ maltese ✠ prime ′ backprime ‵ ldots … dots … dotsc … dotso … cdots ⋯ dotsb ⋯ \
dotsm ⋯ dotsi ⋯ vdots ⋮ ddots ⋱ complement ∁ eth ð mho ℧ Finv Ⅎ Game ⅁ bigstar ★ S § P ¶ \
copyright © pounds £ yen ¥ circledR ® circledS Ⓢ backslash \\ lnot ¬ neg ¬ \
% % # # & & $ $ _ _";
const BINARY: &str = "pm ± mp ∓ times × div ÷ cdot ⋅ centerdot ⋅ ast ∗ star ⋆ circ ∘ \
bullet ∙ cap ∩ cup ∪ uplus ⊎ sqcap ⊓ sqcup ⊔ vee ∨ lor ∨ wedge ∧ land ∧ setminus ∖ \
smallsetminus ∖ wr ≀ diamond ⋄ bigtriangleup △ bigtriangledown ▽ triangleleft ◃ \
triangleright ▹ oplus ⊕ ominus ⊖ otimes ⊗ oslash ⊘ odot ⊙ bigcirc ◯ dagger † ddagger ‡ \
dag † ddag ‡ amalg ⨿ ltimes ⋉ rtimes ⋊ leftthreetimes ⋋ rightthreetimes ⋌ curlywedge ⋏ \
curlyvee ⋎ boxplus ⊞ boxminus ⊟ boxtimes ⊠ boxdot ⊡ dotplus ∔ intercal ⊺ barwedge ⊼ \
veebar ⊻ doublebarwedge ⩞ Cap ⋒ Cup ⋓ divideontimes ⋇ circledast ⊛ circledcirc ⊚ \
circleddash ⊝ gtrdot ⋗ lessdot ⋖";
const RELATIONS: &str = "le ≤ leq ≤ ge ≥ geq ≥ ne ≠ neq ≠ lt < gt > equiv ≡ approx ≈ \
approxeq ≊ sim ∼ simeq ≃ cong ≅ propto ∝ varpropto ∝ ll ≪ gg ≫ lll ⋘ ggg ⋙ prec ≺ succ ≻ \
preceq ⪯ succeq ⪰ subset ⊂ supset ⊃ subseteq ⊆ supseteq ⊇ subseteqq ⫅ supseteqq ⫆ \
subsetneq ⊊ supsetneq ⊋ varsubsetneq ⊊ varsupsetneq ⊋ subsetneqq ⫋ supsetneqq ⫌ \
nsubseteq ⊈ nsupseteq ⊉ sqsubset ⊏ sqsupset ⊐ sqsubseteq ⊑ sqsupseteq ⊒ Subset ⋐ Supset ⋑ \
in ∈ ni ∋ owns ∋ notin ∉ notni ∌ mid ∣ nmid ∤ shortmid ∣ parallel ∥ nparallel ∦ \
shortparallel ∥ perp ⟂ vdash ⊢ dashv ⊣ models ⊨ vDash ⊨ Vdash ⊩ Vvdash ⊪ nvdash ⊬ \
nvDash ⊭ asymp ≍ doteq ≐ doteqdot ≑ Doteq ≑ bowtie ⋈ Join ⋈ smile ⌣ frown ⌢ leqslant ⩽ \
geqslant ⩾ lesssim ≲ gtrsim ≳ lessgtr ≶ gtrless ≷ lesseqgtr ⋚ gtreqless ⋛ nless ≮ ngtr ≯ \
nleq ≰ ngeq ≱ nleqslant ≰ ngeqslant ≱ lneq ⪇ gneq ⪈ lneqq ≨ gneqq ≩ leqq ≦ geqq ≧ \
lessapprox ⪅ gtrapprox ⪆ eqslantless ⪕ eqslantgtr ⪖ nsim ≁ ncong ≇ nprec ⊀ nsucc ⊁ \
npreceq ⋠ nsucceq ⋡ preccurlyeq ≼ succcurlyeq ≽ curlyeqprec ⋞ curlyeqsucc ⋟ precsim ≾ \
succsim ≿ precapprox ⪷ succapprox ⪸ trianglelefteq ⊴ trianglerighteq ⊵ \
ntrianglelefteq ⋬ ntrianglerighteq ⋭ vartriangleleft ⊲ vartriangleright ⊳ lhd ⊲ rhd ⊳ \
unlhd ⊴ unrhd ⊵ ntriangleleft ⋪ ntriangleright ⋫ blacktriangleleft ◀ blacktriangleright ▶ \
triangleq ≜ circeq ≗ bumpeq ≏ Bumpeq ≎ eqcirc ≖ eqsim ≂ risingdotseq ≓ fallingdotseq ≒ \
backsim ∽ backsimeq ⋍ thicksim ∼ thickapprox ≈ between ≬ pitchfork ⋔ therefore ∴ because ∵ \
coloneqq ≔ coloneq ≔ eqqcolon ≕ colonequals ≔ vcentcolon ∶ to → gets ← rightarrow → \
leftarrow ← leftrightarrow ↔ uparrow ↑ downarrow ↓ updownarrow ↕ Rightarrow ⇒ Leftarrow ⇐ \
Leftrightarrow ⇔ Uparrow ⇑ Downarrow ⇓ Updownarrow ⇕ longrightarrow ⟶ longleftarrow ⟵ \
longleftrightarrow ⟷ Longrightarrow ⟹ Longleftarrow ⟸ Longleftrightarrow ⟺ mapsto ↦ \
longmapsto ⟼ hookrightarrow ↪ hookleftarrow ↩ rightharpoonup ⇀ rightharpoondown ⇁ \
leftharpoonup ↼ leftharpoondown ↽ rightleftharpoons ⇌ leftrightharpoons ⇋ nearrow ↗ \
searrow ↘ swarrow ↙ nwarrow ↖ leadsto ⇝ rightsquigarrow ⇝ leftrightsquigarrow ↭ \
nrightarrow ↛ nleftarrow ↚ nRightarrow ⇏ nLeftarrow ⇍ nLeftrightarrow ⇎ \
nleftrightarrow ↮ twoheadrightarrow ↠ twoheadleftarrow ↞ rightarrowtail ↣ \
leftarrowtail ↢ rightrightarrows ⇉ leftleftarrows ⇇ rightleftarrows ⇄ leftrightarrows ⇆ \
upuparrows ⇈ downdownarrows ⇊ upharpoonright ↾ upharpoonleft ↿ downharpoonright ⇂ \
downharpoonleft ⇃ restriction ↾ curvearrowright ↷ curvearrowleft ↶ circlearrowright ↻ \
circlearrowleft ↺ Lsh ↰ Rsh ↱ looparrowright ↬ looparrowleft ↫ multimap ⊸ \
dashrightarrow ⇢ dashleftarrow ⇠ Rrightarrow ⇛ Lleftarrow ⇚";
/// Relations with a wide space on both sides.
const WIDE: &str = "implies ⟹ impliedby ⟸ iff ⟺";
/// Signs with their limits above and below, and those with them at the side.
const SUMS: &str = "sum ∑ prod ∏ coprod ∐ bigcup ⋃ bigcap ⋂ bigsqcup ⨆ bigvee ⋁ bigwedge ⋀ \
bigoplus ⨁ bigotimes ⨂ bigodot ⨀ biguplus ⨄";
const INTEGRALS: &str = "int ∫ iint ∬ iiint ∭ iiiint ⨌ oint ∮ oiint ∯ oiiint ∰ intop ∫ \
smallint ∫";
const OPENING: &str = "{ { lbrace { langle ⟨ lfloor ⌊ lceil ⌈ lvert | lVert ‖ lgroup ⟮ \
lbrack [ ulcorner ⌜ llcorner ⌞ lmoustache ⎰ llbracket ⟦";
const CLOSING: &str = "} } rbrace } rangle ⟩ rfloor ⌋ rceil ⌉ rvert | rVert ‖ rgroup ⟯ \
rbrack ] urcorner ⌝ lrcorner ⌟ rmoustache ⎱ rrbracket ⟧";
const BARS: &str = "| ‖ vert | Vert ‖ mathellipsis …";
const FUNCTIONS: &str = "arccos arcsin arctan arccot arg cos cosh cot coth csc deg dim exp hom \
ker lg ln log sec sin sinh tan tanh sh ch th tg ctg cth arctg arcctg";
/// Functions with their limits below.
const LIMITS: &str = "det gcd inf lim max min Pr sup argmax argmin injlim projlim lcm";
/// Accents, and whether they grow with what is under them.
const ACCENTS: [(&str, &str, bool); 24] = [
    ("hat", "^", false),
    // The combining marks come in several widths.
    ("widehat", "\u{302}", true),
    ("tilde", "~", false),
    ("widetilde", "\u{303}", true),
    ("bar", "¯", false),
    ("vec", "→", false),
    ("dot", "˙", false),
    ("ddot", "¨", false),
    ("dddot", "⃛", false),
    ("check", "ˇ", false),
    ("widecheck", "ˇ", true),
    ("breve", "˘", false),
    ("acute", "´", false),
    ("grave", "`", false),
    ("mathring", "˚", false),
    ("overrightarrow", "→", true),
    ("overleftarrow", "←", true),
    ("overleftrightarrow", "↔", true),
    ("Overrightarrow", "⇒", true),
    ("overrightharpoon", "⇀", true),
    ("overleftharpoon", "↼", true),
    ("overbrace", "⏞", true),
    ("overparen", "⏜", true),
    ("overbracket", "⎴", true),
];
const BELOW: [(&str, &str); 6] = [
    ("underbrace", "⏟"),
    ("underparen", "⏝"),
    ("underbracket", "⎵"),
    ("underrightarrow", "→"),
    ("underleftarrow", "←"),
    ("underleftrightarrow", "↔"),
];
const LONG_ARROWS: [(&str, &str); 14] = [
    ("xrightarrow", "→"),
    ("xleftarrow", "←"),
    ("xleftrightarrow", "↔"),
    ("xRightarrow", "⇒"),
    ("xLeftarrow", "⇐"),
    ("xLeftrightarrow", "⇔"),
    ("xmapsto", "↦"),
    ("xhookrightarrow", "↪"),
    ("xhookleftarrow", "↩"),
    ("xrightharpoonup", "⇀"),
    ("xrightharpoondown", "⇁"),
    ("xleftharpoonup", "↼"),
    ("xrightleftharpoons", "⇌"),
    ("xlongequal", "="),
];
const SPACES: [(&str, f32); 17] = [
    (",", 0.1667),
    ("thinspace", 0.1667),
    (":", 0.2222),
    (">", 0.2222),
    ("medspace", 0.2222),
    (";", 0.2778),
    ("thickspace", 0.2778),
    ("!", -0.1667),
    ("negthinspace", -0.1667),
    ("negmedspace", -0.2222),
    ("negthickspace", -0.2778),
    (" ", 0.25),
    ("\n", 0.25),
    ("space", 0.25),
    ("enspace", 0.5),
    ("quad", 1.0),
    ("qquad", 2.0),
];
/// Commands that change nothing here.
const NOTHING: &str = "nonumber notag relax displaylimits allowbreak nobreak strut mathstrut \
hfill hfil noindent centering break par null";
/// Commands followed by a name that is not shown.
const NAMES: &str = "label mathchoice hypertarget";

/// The character `name` stands for in one of the tables above.
fn find(table: &'static str, name: &str) -> Option<&'static str> {
    let mut words = table.split_ascii_whitespace();
    while let (Some(n), Some(sign)) = (words.next(), words.next()) {
        if n == name {
            return Some(sign);
        }
    }
    None
}

fn listed(table: &str, name: &str) -> bool {
    table.split_ascii_whitespace().any(|n| n == name)
}

/// Something this module does not know, or a formula that is not one.
#[derive(Debug)]
struct Unknown;
type Res<T> = Result<T, Unknown>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    Ord,
    /// A big sign or a function's name; its limits go above and below.
    Op {
        limits: bool,
    },
    Bin,
    Rel,
    Open,
    Close,
    Punct,
    /// A fraction.
    Inner,
    Space,
}

/// Where the spaces of an operator go once its neighbours are known.
const MARK: &str = "\u{1}";

/// One thing in a row: a single MathML element.
#[derive(Clone, Debug)]
struct Atom {
    class: Class,
    html: String,
}

fn atom(class: Class, html: impl Into<String>) -> Atom {
    Atom {
        class,
        html: html.into(),
    }
}

fn mo(class: Class, sign: &str) -> Atom {
    let s = esc(sign);
    atom(class, format!("<mo{MARK} stretchy=\"false\">{s}</mo>"))
}

/// A sum or an integral, larger in a formula of its own. Its size has to be asked for: it
/// goes by the form otherwise, and that says how much space there is.
fn big(sign: &str) -> String {
    format!("<mo{MARK} largeop=\"true\">{sign}</mo>")
}

fn space(em: f32) -> String {
    format!("<mspace width=\"{em}em\"/>")
}

/// A row's markup, spaced as TeX does; `script`: in a sub- or superscript, `after`:
/// something stands before it.
fn spaced(atoms: Vec<Atom>, script: bool, after: bool) -> Vec<(Class, String)> {
    let mut out: Vec<(Class, String)> = Vec::with_capacity(atoms.len());
    let mut prev = after.then_some(Class::Ord);
    let n = atoms.len();
    let ends: Vec<bool> = (0..n)
        .map(|i| {
            let next = atoms[i + 1..].iter().find(|a| a.class != Class::Space);
            next.is_none_or(|a| matches!(a.class, Class::Rel | Class::Close | Class::Punct))
        })
        .collect();
    for (a, end) in atoms.into_iter().zip(ends) {
        let mut class = a.class;
        if class == Class::Bin
            && (end
                || matches!(
                    prev,
                    None | Some(
                        Class::Bin | Class::Rel | Class::Open | Class::Punct | Class::Op { .. }
                    )
                ))
        {
            class = Class::Ord;
        }
        let side = match class {
            Class::Bin if !script => "0.2222em",
            Class::Rel if !script => "0.2778em",
            _ => "0",
        };
        let mut html = a.html.replacen(
            MARK,
            &format!(" form=\"infix\" lspace=\"{side}\" rspace=\"{side}\""),
            1,
        );
        let op = |c| matches!(c, Class::Op { .. });
        let thin = match (prev, class) {
            (Some(p), c) if op(p) => op(c) || c == Class::Ord || c == Class::Inner && !script,
            (Some(Class::Ord | Class::Close | Class::Inner), c) if op(c) => true,
            (Some(Class::Ord | Class::Close | Class::Inner), Class::Inner)
            | (Some(Class::Inner), Class::Ord | Class::Open)
            | (Some(Class::Punct), _) => !script && class != Class::Space,
            _ => false,
        };
        if thin {
            html.insert_str(0, &space(0.1667));
        }
        if class != Class::Space {
            prev = Some(class);
        }
        out.push((class, html));
    }
    out
}

/// A row as one element.
fn row(atoms: Vec<Atom>, script: bool) -> String {
    let one = atoms.len() == 1;
    let v = spaced(atoms, script, false);
    let all: String = v.into_iter().map(|(_, h)| h).collect();
    if one {
        all
    } else {
        format!("<mrow>{all}</mrow>")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Font {
    Upright,
    Italic,
    Bold,
    BoldItalic,
    Script,
    Fraktur,
    Double,
    Sans,
    Mono,
}

const FONTS: [(&str, Font); 20] = [
    ("mathrm", Font::Upright),
    ("mathup", Font::Upright),
    ("mathnormal", Font::Italic),
    ("mathit", Font::Italic),
    ("mathbf", Font::Bold),
    ("bold", Font::Bold),
    ("boldsymbol", Font::BoldItalic),
    ("bm", Font::BoldItalic),
    ("pmb", Font::BoldItalic),
    ("mathbfit", Font::BoldItalic),
    ("mathcal", Font::Script),
    ("mathscr", Font::Script),
    ("mathfrak", Font::Fraktur),
    ("frak", Font::Fraktur),
    ("mathbb", Font::Double),
    ("Bbb", Font::Double),
    ("mathds", Font::Double),
    ("mathsf", Font::Sans),
    ("mathtt", Font::Mono),
    ("mathbbm", Font::Double),
];

/// `c` in a font, by the letters Unicode has for mathematics.
fn styled(c: char, font: Font) -> char {
    let known = match (font, c) {
        (Font::Script, 'B') => 'ℬ',
        (Font::Script, 'E') => 'ℰ',
        (Font::Script, 'F') => 'ℱ',
        (Font::Script, 'H') => 'ℋ',
        (Font::Script, 'I') => 'ℐ',
        (Font::Script, 'L') => 'ℒ',
        (Font::Script, 'M') => 'ℳ',
        (Font::Script, 'R') => 'ℛ',
        (Font::Script, 'e') => 'ℯ',
        (Font::Script, 'g') => 'ℊ',
        (Font::Script, 'o') => 'ℴ',
        (Font::Fraktur, 'C') => 'ℭ',
        (Font::Fraktur, 'H') => 'ℌ',
        (Font::Fraktur, 'I') => 'ℑ',
        (Font::Fraktur, 'R') => 'ℜ',
        (Font::Fraktur, 'Z') => 'ℨ',
        (Font::Double, 'C') => 'ℂ',
        (Font::Double, 'H') => 'ℍ',
        (Font::Double, 'N') => 'ℕ',
        (Font::Double, 'P') => 'ℙ',
        (Font::Double, 'Q') => 'ℚ',
        (Font::Double, 'R') => 'ℝ',
        (Font::Double, 'Z') => 'ℤ',
        (Font::Italic, 'h') => 'ℎ',
        _ => '\0',
    };
    if known != '\0' {
        return known;
    }
    let (upper, lower, digit, greek) = match font {
        Font::Upright => return c,
        Font::Italic => (0x1D434, 0x1D44E, 0, 0x1D6FC),
        Font::Bold => (0x1D400, 0x1D41A, 0x1D7CE, 0x1D6C2),
        Font::BoldItalic => (0x1D468, 0x1D482, 0x1D7CE, 0x1D736),
        Font::Script => (0x1D49C, 0x1D4B6, 0, 0),
        Font::Fraktur => (0x1D504, 0x1D51E, 0, 0),
        Font::Double => (0x1D538, 0x1D552, 0x1D7D8, 0),
        Font::Sans => (0x1D5A0, 0x1D5BA, 0x1D7E2, 0),
        Font::Mono => (0x1D670, 0x1D68A, 0x1D7F6, 0),
    };
    let shifted = |base: u32, first: char| char::from_u32(base + (c as u32 - first as u32));
    match c {
        'A'..='Z' => shifted(upper, 'A'),
        'a'..='z' => shifted(lower, 'a'),
        '0'..='9' if digit != 0 => shifted(digit, '0'),
        'α'..='ω' if greek != 0 => shifted(greek, 'α'),
        // The capitals come 26 places before.
        'Α'..='Ω' if matches!(font, Font::Bold | Font::BoldItalic) => shifted(greek - 26, 'Α'),
        _ => None,
    }
    .unwrap_or(c)
}

/// A colour as CSS may have it: a name, `#` and digits, or TeX's models.
fn colour(model: Option<&str>, value: &str) -> Res<String> {
    let v = value.trim();
    let numbers = || -> Vec<f32> { v.split(',').filter_map(|n| n.trim().parse().ok()).collect() };
    let css = match model.map(str::trim) {
        Some("HTML") => format!("#{v}"),
        Some(m @ ("rgb" | "RGB")) => {
            let k = if m == "rgb" { 255.0 } else { 1.0 };
            let [r, g, b] = numbers()[..] else {
                return Err(Unknown);
            };
            format!("rgb({} {} {})", r * k, g * k, b * k)
        }
        Some("gray") => format!(
            "rgb({0} {0} {0})",
            numbers().first().ok_or(Unknown)? * 255.0
        ),
        Some(_) => return Err(Unknown),
        None => v.to_ascii_lowercase(),
    };
    let fine = |c: char| c.is_ascii_alphanumeric() || matches!(c, '#' | '(' | ')' | ' ' | '.');
    if css.is_empty() || !css.chars().all(fine) {
        return Err(Unknown);
    }
    // One made for a dark page would not be seen on this one.
    Ok(if crate::html::pale(&css) {
        "inherit".into()
    } else {
        css
    })
}

/// A TeX length in `em`.
fn length(s: &str) -> Res<f32> {
    let s = s.trim();
    let at = s.find(|c: char| c.is_ascii_alphabetic()).ok_or(Unknown)?;
    let n: f32 = s[..at].trim().parse().map_err(|_| Unknown)?;
    let unit = match s[at..].trim() {
        "em" => 1.0,
        "ex" => 0.43,
        "mu" => 1.0 / 18.0,
        "pt" => 0.1,
        "px" => 0.0625,
        "cm" => 2.845,
        "mm" => 0.2845,
        "in" => 7.227,
        _ => return Err(Unknown),
    };
    Ok((n * unit).clamp(-20.0, 40.0))
}

#[derive(Clone, Debug)]
struct Macro {
    args: usize,
    /// What the first argument is when it is left out.
    usual: Option<String>,
    body: String,
}

/// Converts the formulas of one document, which share the macros it defines.
#[derive(Default)]
pub struct Tex {
    macros: HashMap<String, Macro>,
}

impl Tex {
    /// The MathML of `src`, on a line of its own if `display`. An inline one comes in
    /// pieces, so that a line can break after a relation as TeX's do. `None` when there is
    /// something in it that cannot be shown.
    pub fn convert(&mut self, src: &str, display: bool) -> Option<String> {
        if src.len() > MAX_LEN {
            return None;
        }
        let mut r = Reader {
            src: src
                .chars()
                .filter(|c| !matches!(c, '\u{0}'..='\u{8}'))
                .collect(),
            at: 0,
            macros: &mut self.macros,
            calls: 0,
            depth: 0,
            font: None,
        };
        r.whole(display).ok()
    }
}

struct Reader<'a> {
    src: Vec<char>,
    at: usize,
    macros: &'a mut HashMap<String, Macro>,
    calls: usize,
    depth: usize,
    font: Option<Font>,
}

/// How the columns of a table are set.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Columns {
    /// Pairs, right and left, that meet at the `&`.
    Aligned,
    Centred,
    Left,
}

impl Reader<'_> {
    fn whole(&mut self, display: bool) -> Res<String> {
        const NS: &str = "xmlns=\"http://www.w3.org/1998/Math/MathML\"";
        let first = self.list()?;
        let mut rows = vec![first];
        while self.newline()? {
            rows.push(self.list()?);
        }
        if self.at < self.src.len() {
            return Err(Unknown);
        }
        while rows.len() > 1 && rows.last().is_some_and(Vec::is_empty) {
            rows.pop();
        }
        if rows.iter().all(Vec::is_empty) {
            // Nothing but definitions.
            return Ok(String::new());
        }
        if display {
            let inside = if rows.len() == 1 {
                row(rows.remove(0), false)
            } else {
                let rows = rows.into_iter().map(|r| (vec![r], false)).collect();
                table(rows, Columns::Centred, "displaystyle=\"true\"", "0.3em 0")
            };
            return Ok(format!("<math {NS} display=\"block\">{inside}</math>"));
        }
        if rows.len() > 1 {
            return Err(Unknown);
        }
        let mut out = String::new();
        let mut piece = String::new();
        let mut open = 0i32;
        for (class, html) in spaced(rows.remove(0), false, false) {
            piece.push_str(&html);
            match class {
                Class::Open => open += 1,
                Class::Close => open -= 1,
                Class::Rel | Class::Bin if open <= 0 => {
                    out.push_str(&format!("<math {NS}><mrow>{piece}</mrow></math>"));
                    piece.clear();
                }
                _ => {}
            }
        }
        if !piece.is_empty() {
            out.push_str(&format!("<math {NS}><mrow>{piece}</mrow></math>"));
        }
        Ok(out)
    }

    fn peek(&self) -> Option<char> {
        self.src.get(self.at).copied()
    }

    /// Past spaces and comments, to the next character.
    fn next_sign(&mut self) -> Option<char> {
        loop {
            match self.peek()? {
                '%' => {
                    while self.peek().is_some_and(|c| c != '\n') {
                        self.at += 1;
                    }
                }
                c if c.is_whitespace() => self.at += 1,
                c => return Some(c),
            }
        }
    }

    /// The command at the backslash at `at` (its name, and where it ends).
    fn command_at(&self, at: usize) -> Option<(String, usize)> {
        if self.src.get(at) != Some(&'\\') {
            return None;
        }
        let first = *self.src.get(at + 1)?;
        if !first.is_ascii_alphabetic() {
            return Some((first.to_string(), at + 2));
        }
        let rest = &self.src[at + 1..];
        let n = rest.iter().take_while(|c| c.is_ascii_alphabetic()).count();
        Some((rest[..n].iter().collect(), at + 1 + n))
    }

    fn next_command(&mut self) -> Option<(String, usize)> {
        self.next_sign()?;
        self.command_at(self.at)
    }

    /// Takes `c` if it comes next.
    fn take(&mut self, c: char) -> bool {
        let is = self.next_sign() == Some(c);
        self.at += usize::from(is);
        is
    }

    /// Takes `\\` (with the space that may be asked for below it).
    fn newline(&mut self) -> Res<bool> {
        let Some((name, end)) = self.next_command() else {
            return Ok(false);
        };
        if !matches!(name.as_str(), "\\" | "newline" | "cr") {
            return Ok(false);
        }
        self.at = end;
        if self.peek() == Some('*') {
            self.at += 1;
        }
        if self.peek() == Some('[') {
            self.bracket()?;
        }
        Ok(true)
    }

    /// `{…}` as it is written, or the one character or command that stands for it.
    fn raw(&mut self) -> Res<String> {
        match self.next_sign().ok_or(Unknown)? {
            '{' => {
                let start = self.at + 1;
                let mut depth = 0;
                while let Some(c) = self.peek() {
                    match c {
                        '\\' => self.at += 1,
                        '{' => depth += 1,
                        '}' => {
                            depth -= 1;
                            if depth == 0 {
                                self.at += 1;
                                return Ok(self.src[start..self.at - 1].iter().collect());
                            }
                        }
                        _ => {}
                    }
                    self.at += 1;
                }
                Err(Unknown)
            }
            '}' => Err(Unknown),
            '\\' => {
                let (name, end) = self.command_at(self.at).ok_or(Unknown)?;
                self.at = end;
                Ok(format!("\\{name}"))
            }
            c => {
                self.at += 1;
                Ok(c.to_string())
            }
        }
    }

    /// `[…]`, if it comes next.
    fn bracket(&mut self) -> Res<Option<String>> {
        if self.next_sign() != Some('[') {
            return Ok(None);
        }
        let start = self.at + 1;
        let mut depth = 0;
        while let Some(c) = self.peek() {
            match c {
                '\\' => self.at += 1,
                '{' => depth += 1,
                '}' => depth -= 1,
                ']' if depth == 0 => {
                    self.at += 1;
                    return Ok(Some(self.src[start..self.at - 1].iter().collect()));
                }
                _ => {}
            }
            self.at += 1;
        }
        Err(Unknown)
    }

    /// Reads `text` as a row of its own.
    fn inner(&mut self, text: &str) -> Res<Vec<Atom>> {
        self.apart(text, Self::list)
    }

    /// An argument: a group, or the next single thing.
    fn arg(&mut self) -> Res<Vec<Atom>> {
        match self.next_sign().ok_or(Unknown)? {
            '{' => self.group(),
            '}' | '^' | '_' | '&' => Err(Unknown),
            _ => {
                self.deeper()?;
                let one = self.one(true);
                self.depth -= 1;
                Ok(one?.into_iter().collect())
            }
        }
    }

    fn deeper(&mut self) -> Res<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(Unknown);
        }
        Ok(())
    }

    fn group(&mut self) -> Res<Vec<Atom>> {
        self.at += 1;
        let list = self.list()?;
        if !self.take('}') {
            return Err(Unknown);
        }
        Ok(list)
    }

    fn one_arg(&mut self) -> Res<String> {
        Ok(row(self.arg()?, false))
    }

    /// Atoms up to whatever ends the row: `}`, `&`, `\\`, `\end`, `\right` or the end.
    fn list(&mut self) -> Res<Vec<Atom>> {
        self.deeper()?;
        let font = self.font;
        let list = self.atoms();
        self.font = font;
        self.depth -= 1;
        list
    }

    fn atoms(&mut self) -> Res<Vec<Atom>> {
        let mut out: Vec<Atom> = Vec::new();
        while let Some(c) = self.next_sign() {
            if matches!(c, '}' | '&') {
                break;
            }
            if c == '\\' {
                let (name, end) = self.command_at(self.at).ok_or(Unknown)?;
                match name.as_str() {
                    "\\" | "newline" | "cr" | "end" | "right" => break,
                    // What stands before and after, one above the other.
                    "over" | "choose" | "atop" | "brace" | "brack" => {
                        self.at = end;
                        let above = row(std::mem::take(&mut out), false);
                        let below = row(self.atoms()?, false);
                        out.push(match name.as_str() {
                            "over" => atom(Class::Inner, fraction(&above, &below)),
                            "atop" => atom(Class::Inner, stacked(&above, &below)),
                            "choose" => between("(", &stacked(&above, &below), ")"),
                            "brace" => between("{", &stacked(&above, &below), "}"),
                            _ => between("[", &stacked(&above, &below), "]"),
                        });
                        break;
                    }
                    "displaystyle" | "textstyle" | "scriptstyle" | "scriptscriptstyle"
                    | "color" => {
                        self.at = end;
                        let attr = match name.as_str() {
                            "color" => {
                                let model = self.bracket()?;
                                let c = colour(model.as_deref(), &self.raw()?)?;
                                format!("style=\"color:{c}\"")
                            }
                            "displaystyle" => "displaystyle=\"true\" scriptlevel=\"0\"".into(),
                            "textstyle" => "displaystyle=\"false\" scriptlevel=\"0\"".into(),
                            "scriptstyle" => "displaystyle=\"false\" scriptlevel=\"1\"".into(),
                            _ => "displaystyle=\"false\" scriptlevel=\"2\"".into(),
                        };
                        let rest = row(self.atoms()?, false);
                        out.push(atom(Class::Ord, format!("<mstyle {attr}>{rest}</mstyle>")));
                        break;
                    }
                    _ => {}
                }
            }
            if let Some(a) = self.one(false)? {
                let a = self.scripts(a)?;
                out.push(a);
            }
            if self.src.len() > MAX_LEN {
                return Err(Unknown);
            }
        }
        Ok(out)
    }

    /// The sub- and superscripts after `base`.
    fn scripts(&mut self, base: Atom) -> Res<Atom> {
        let Class::Op { limits: usual } = base.class else {
            return self.scripts_at(base, false, false);
        };
        let mut limits = usual;
        let mut said = false;
        while let Some((name, end)) = self.next_command() {
            match name.as_str() {
                "limits" => (limits, said) = (true, true),
                "nolimits" => limits = false,
                "displaylimits" => {}
                _ => break,
            }
            self.at = end;
        }
        self.scripts_at(base, limits, said)
    }

    fn scripts_at(&mut self, base: Atom, limits: bool, always: bool) -> Res<Atom> {
        let (mut sub, mut sup): (Option<String>, Option<String>) = (None, None);
        let mut primes = 0;
        loop {
            match self.next_sign() {
                Some('\'' | '’') if sup.is_none() => {
                    self.at += 1;
                    primes += 1;
                }
                Some('_') if sub.is_none() => {
                    self.at += 1;
                    sub = Some(row(self.arg()?, true));
                }
                Some('^') if sup.is_none() => {
                    self.at += 1;
                    sup = Some(row(self.arg()?, true));
                }
                Some('_' | '^') => return Err(Unknown),
                _ => break,
            }
        }
        if primes > 0 {
            let marks = ["′", "″", "‴", "⁗"].get(primes - 1);
            let marks = marks.map_or_else(|| "′".repeat(primes), |m| (*m).to_owned());
            let marks = format!("<mo lspace=\"0\" rspace=\"0\">{marks}</mo>");
            sup = Some(match sup {
                Some(s) => format!("<mrow>{marks}{s}</mrow>"),
                None => marks,
            });
        }
        let mut b = base.html;
        if always {
            b = b.replacen("<mo", "<mo movablelimits=\"false\"", 1);
        }
        let html = match (limits, sub, sup) {
            (_, None, None) => b,
            (true, Some(d), None) => format!("<munder>{b}{d}</munder>"),
            (true, None, Some(u)) => format!("<mover>{b}{u}</mover>"),
            (true, Some(d), Some(u)) => format!("<munderover>{b}{d}{u}</munderover>"),
            (false, Some(d), None) => format!("<msub>{b}{d}</msub>"),
            (false, None, Some(u)) => format!("<msup>{b}{u}</msup>"),
            (false, Some(d), Some(u)) => format!("<msubsup>{b}{d}{u}</msubsup>"),
        };
        Ok(atom(base.class, html))
    }

    /// The next thing; `single`: one digit or letter, as an argument without braces is.
    fn one(&mut self, single: bool) -> Res<Option<Atom>> {
        let c = self.next_sign().ok_or(Unknown)?;
        let some = |a| Ok(Some(a));
        match c {
            '\\' => return self.command(),
            '{' => {
                let inside = self.group()?;
                return some(atom(Class::Ord, row(inside, false)));
            }
            // Scripts of nothing.
            '^' | '_' | '\'' => return some(atom(Class::Ord, "<mrow></mrow>")),
            _ => {}
        }
        self.at += 1;
        if c.is_ascii_digit() || c == '.' && self.peek().is_some_and(|d| d.is_ascii_digit()) {
            let mut n = c.to_string();
            while !single && let Some(d) = self.peek() {
                let point = d == '.'
                    && !n.contains('.')
                    && self.src.get(self.at + 1).is_some_and(char::is_ascii_digit);
                if !d.is_ascii_digit() && !point {
                    break;
                }
                n.push(d);
                self.at += 1;
            }
            if let Some(f) = self.font {
                n = n.chars().map(|c| styled(c, f)).collect();
            }
            return some(atom(Class::Ord, format!("<mn>{n}</mn>")));
        }
        if c.is_ascii_alphabetic() {
            let Some(f) = self.font.filter(|f| *f != Font::Italic) else {
                return some(atom(Class::Ord, format!("<mi>{c}</mi>")));
            };
            let mut word = styled(c, f).to_string();
            while !single && let Some(d) = self.peek().filter(char::is_ascii_alphabetic) {
                word.push(styled(d, f));
                self.at += 1;
            }
            let how = if word.chars().nth(1).is_none() {
                " mathvariant=\"normal\""
            } else {
                ""
            };
            return some(atom(Class::Ord, format!("<mi{how}>{word}</mi>")));
        }
        some(match c {
            '+' => mo(Class::Bin, "+"),
            '-' | '−' => mo(Class::Bin, "−"),
            '*' => mo(Class::Bin, "∗"),
            '=' | '<' | '>' | ':' => mo(Class::Rel, c.encode_utf8(&mut [0; 4])),
            '(' | '[' => mo(Class::Open, c.encode_utf8(&mut [0; 4])),
            ')' | ']' | '!' | '?' => mo(Class::Close, c.encode_utf8(&mut [0; 4])),
            ',' | ';' => mo(Class::Punct, c.encode_utf8(&mut [0; 4])),
            '|' | '/' | '.' => mo(Class::Ord, c.encode_utf8(&mut [0; 4])),
            '~' => atom(Class::Space, space(0.25)),
            '#' | '$' | '&' | '}' => return Err(Unknown),
            c if c.is_alphabetic() && !matches!(c, 'α'..='ω' | 'Α'..='Ω') => {
                // Words of the text around it.
                let mut word = c.to_string();
                while !single && let Some(d) = self.peek() {
                    if d.is_ascii() || !(d.is_alphanumeric() || "，。；：、".contains(d)) {
                        break;
                    }
                    word.push(d);
                    self.at += 1;
                }
                atom(Class::Ord, format!("<mtext>{}</mtext>", esc(&word)))
            }
            c if c.is_alphabetic() => atom(Class::Ord, format!("<mi>{c}</mi>")),
            c => match self.sign(c) {
                Some(a) => a,
                None => atom(
                    Class::Ord,
                    format!("<mtext>{}</mtext>", esc(c.encode_utf8(&mut [0; 4]))),
                ),
            },
        })
    }

    /// A sign written as itself instead of by its name.
    fn sign(&self, c: char) -> Option<Atom> {
        let mut b = [0; 4];
        let s: &str = c.encode_utf8(&mut b);
        let has = |t: &str| {
            t.split_ascii_whitespace()
                .skip(1)
                .step_by(2)
                .any(|x| x == s)
        };
        [
            (BINARY, Class::Bin),
            (RELATIONS, Class::Rel),
            (SUMS, Class::Op { limits: true }),
            (INTEGRALS, Class::Op { limits: false }),
            (OPENING, Class::Open),
            (CLOSING, Class::Close),
        ]
        .iter()
        .find(|(t, _)| has(t))
        .map(|(_, class)| match class {
            Class::Op { .. } => atom(*class, big(s)),
            _ => mo(*class, s),
        })
    }

    fn command(&mut self) -> Res<Option<Atom>> {
        let (name, end) = self.command_at(self.at).ok_or(Unknown)?;
        self.at = end;
        let name = name.as_str();
        let some = |a| Ok(Some(a));
        if let Some(m) = self.macros.get(name).cloned() {
            self.expand(&m)?;
            // What it became is read as if it had been written there; it may be nothing.
            return match self.next_sign() {
                None | Some('}' | '&') => Ok(None),
                Some('\\') if self.ends_here() => Ok(None),
                _ => self.one(false),
            };
        }
        if let Some(s) = find(LETTERS, name) {
            let s = match (self.font, s.chars().next()) {
                (Some(f @ (Font::Bold | Font::BoldItalic)), Some(c)) => styled(c, f).to_string(),
                _ => s.to_owned(),
            };
            return some(atom(Class::Ord, format!("<mi>{s}</mi>")));
        }
        if let Some(s) = find(SIGNS, name) {
            let s = match (self.font, s.chars().next()) {
                (Some(f @ (Font::Bold | Font::BoldItalic)), Some(c)) => styled(c, f).to_string(),
                _ => s.to_owned(),
            };
            let s = esc(&s);
            return some(atom(
                Class::Ord,
                format!("<mi mathvariant=\"normal\">{s}</mi>"),
            ));
        }
        for (table, class) in [
            (BINARY, Class::Bin),
            (RELATIONS, Class::Rel),
            (OPENING, Class::Open),
            (CLOSING, Class::Close),
            (BARS, Class::Ord),
        ] {
            if let Some(s) = find(table, name) {
                return some(mo(class, s));
            }
        }
        if let Some(s) = find(WIDE, name) {
            let a = mo(Class::Rel, s).html;
            let gap = space(0.2778);
            return some(atom(Class::Rel, format!("<mrow>{gap}{a}{gap}</mrow>")));
        }
        for (table, limits) in [(SUMS, true), (INTEGRALS, false)] {
            if let Some(s) = find(table, name) {
                return some(atom(Class::Op { limits }, big(s)));
            }
        }
        if listed(FUNCTIONS, name) {
            return some(function(name, false));
        }
        if listed(LIMITS, name) {
            return some(function(name, true));
        }
        if let Some((_, em)) = SPACES.iter().find(|s| s.0 == name) {
            return some(atom(Class::Space, space(*em)));
        }
        if listed(NOTHING, name) {
            return Ok(None);
        }
        if listed(NAMES, name) {
            self.raw()?;
            return Ok(None);
        }
        if let Some((_, font)) = FONTS.iter().find(|f| f.0 == name) {
            let before = self.font.replace(*font);
            let inside = self.arg();
            self.font = before;
            let inside = inside?;
            // A bold sign is still a sign.
            if let [a] = &inside[..] {
                return some(a.clone());
            }
            return some(atom(Class::Ord, row(inside, false)));
        }
        if let Some((_, mark, grows)) = ACCENTS.iter().find(|a| a.0 == name) {
            let base = self.one_arg()?;
            let class = if mark.starts_with(['⏞', '⏜', '⎴']) {
                Class::Op { limits: true }
            } else {
                Class::Ord
            };
            let html = format!(
                "<mover accent=\"true\">{base}<mo stretchy=\"{grows}\">{}</mo></mover>",
                esc(mark)
            );
            return some(atom(class, html));
        }
        if let Some((_, mark)) = BELOW.iter().find(|a| a.0 == name) {
            let base = self.one_arg()?;
            let html = format!("<munder>{base}<mo stretchy=\"true\">{mark}</mo></munder>");
            return some(atom(Class::Op { limits: true }, html));
        }
        if let Some((_, arrow)) = LONG_ARROWS.iter().find(|a| a.0 == name) {
            let below = self.bracket()?;
            let below = below.map(|b| self.inner(&b)).transpose()?;
            let above = row(self.arg()?, true);
            // Some room, so the arrow is longer than what stands on it.
            let pad = |s: &str| format!("<mrow>{0}{s}{0}</mrow>", space(0.8));
            let arrow = format!("<mo{MARK} stretchy=\"true\">{arrow}</mo>");
            let above = pad(&above);
            let html = match below {
                Some(b) => {
                    let below = pad(&row(b, true));
                    format!("<munderover>{arrow}{below}{above}</munderover>")
                }
                None => format!("<mover>{arrow}{above}</mover>"),
            };
            return some(atom(Class::Rel, html));
        }
        self.structure(name)
    }

    /// Whether a command that ends the row comes next.
    fn ends_here(&self) -> bool {
        self.command_at(self.at)
            .is_some_and(|(n, _)| matches!(n.as_str(), "\\" | "newline" | "cr" | "end" | "right"))
    }

    fn structure(&mut self, name: &str) -> Res<Option<Atom>> {
        let some = |a| Ok(Some(a));
        some(match name {
            "frac" | "dfrac" | "tfrac" | "cfrac" => {
                if name == "cfrac" {
                    self.bracket()?;
                }
                let (n, d) = (self.one_arg()?, self.one_arg()?);
                let f = fraction(&n, &d);
                let f = match name {
                    "frac" => f,
                    "tfrac" => {
                        format!("<mstyle displaystyle=\"false\" scriptlevel=\"0\">{f}</mstyle>")
                    }
                    _ => format!("<mstyle displaystyle=\"true\" scriptlevel=\"0\">{f}</mstyle>"),
                };
                atom(Class::Inner, f)
            }
            "binom" | "dbinom" | "tbinom" => {
                let (n, d) = (self.one_arg()?, self.one_arg()?);
                between("(", &stacked(&n, &d), ")")
            }
            "sqrt" => match self.bracket()? {
                Some(n) => {
                    let n = row(self.inner(&n)?, true);
                    let x = self.one_arg()?;
                    atom(Class::Ord, format!("<mroot>{x}{n}</mroot>"))
                }
                None => atom(Class::Ord, format!("<msqrt>{}</msqrt>", self.one_arg()?)),
            },
            "overline" => atom(Class::Ord, line(&self.one_arg()?, "top")),
            "underline" | "underbar" => atom(Class::Ord, line(&self.one_arg()?, "bottom")),
            "overset" | "stackrel" => {
                let (up, base) = (row(self.arg()?, true), self.arg()?);
                let class = match &base[..] {
                    [a] if name == "overset" => a.class,
                    _ => Class::Rel,
                };
                let b = row(base, true);
                atom(class, format!("<mover>{b}{up}</mover>"))
            }
            "underset" => {
                let (down, base) = (row(self.arg()?, true), self.arg()?);
                let class = if let [a] = &base[..] {
                    a.class
                } else {
                    Class::Ord
                };
                let b = row(base, true);
                atom(class, format!("<munder>{b}{down}</munder>"))
            }
            "left" => {
                let open = self.fence()?;
                let inside = row(self.list()?, false);
                let (n, end) = self.next_command().ok_or(Unknown)?;
                if n != "right" {
                    return Err(Unknown);
                }
                self.at = end;
                let close = self.fence()?;
                between(&open, &inside, &close)
            }
            "middle" => {
                let f = self.fence()?;
                let sides = "lspace=\"0.2em\" rspace=\"0.2em\"";
                atom(
                    Class::Ord,
                    format!(
                        "<mo form=\"infix\" {sides} stretchy=\"true\">{}</mo>",
                        esc(&f)
                    ),
                )
            }
            n if n.starts_with(['b', 'B']) && Self::big(n).is_some() => {
                let (class, em) = Self::big(n).ok_or(Unknown)?;
                let f = self.fence()?;
                atom(
                    class,
                    format!(
                        "<mo{MARK} stretchy=\"true\" symmetric=\"true\" minsize=\"{em}em\" maxsize=\"{em}em\">{}</mo>",
                        esc(&f)
                    ),
                )
            }
            "not" => {
                let base = self.arg()?;
                let [a] = &base[..] else {
                    return Err(Unknown);
                };
                let end = a.html.find("</").ok_or(Unknown)?;
                let struck = format!("{}\u{338}{}", &a.html[..end], &a.html[end..]);
                atom(a.class, struck)
            }
            "text" | "textrm" | "textnormal" | "textup" | "mbox" | "hbox" | "textbf" | "textit"
            | "emph" | "texttt" | "textsf" | "textmd" => {
                let t = self.raw()?;
                self.words(&t, name)?
            }
            "operatorname" => {
                let star = self.peek() == Some('*');
                self.at += usize::from(star);
                let before = self.font.replace(Font::Upright);
                let inside = self.arg();
                self.font = before;
                let limits = star;
                atom(Class::Op { limits }, row(inside?, false))
            }
            "limsup" | "liminf" | "varlimsup" | "varliminf" => {
                let end = &name[name.len() - 3..];
                let html = format!("<mo movablelimits=\"true\"{MARK}>lim\u{2009}{end}</mo>");
                atom(Class::Op { limits: true }, html)
            }
            "bmod" => atom(Class::Bin, format!("<mo{MARK}>mod</mo>")),
            "pmod" | "pod" => {
                let n = self.one_arg()?;
                let word = if name == "pmod" { "mod" } else { "" };
                let gap = if name == "pmod" {
                    space(0.3333)
                } else {
                    String::new()
                };
                atom(
                    Class::Ord,
                    format!(
                        "<mrow>{}<mo stretchy=\"false\">(</mo><mi>{word}</mi>{gap}{n}<mo stretchy=\"false\">)</mo></mrow>",
                        space(1.0)
                    ),
                )
            }
            "mod" => atom(
                Class::Ord,
                format!("<mrow>{}<mi>mod</mi>{}</mrow>", space(1.0), space(0.3333)),
            ),
            "mathop" => atom(Class::Op { limits: true }, self.one_arg()?),
            "mathbin" => atom(Class::Bin, self.one_arg()?),
            "mathrel" => atom(Class::Rel, self.one_arg()?),
            "mathopen" => atom(Class::Open, self.one_arg()?),
            "mathclose" => atom(Class::Close, self.one_arg()?),
            "mathpunct" => atom(Class::Punct, self.one_arg()?),
            "mathord" | "mathinner" | "smash" | "ensuremath" => {
                if name == "smash" {
                    self.bracket()?;
                }
                atom(Class::Ord, self.one_arg()?)
            }
            "colon" => atom(
                Class::Ord,
                format!(
                    "<mrow><mo lspace=\"0\" rspace=\"0\">:</mo>{}</mrow>",
                    space(0.3)
                ),
            ),
            "phantom" => atom(
                Class::Ord,
                format!("<mphantom>{}</mphantom>", self.one_arg()?),
            ),
            "hphantom" => atom(
                Class::Ord,
                format!(
                    "<mpadded height=\"0\" depth=\"0\"><mphantom>{}</mphantom></mpadded>",
                    self.one_arg()?
                ),
            ),
            "vphantom" => atom(
                Class::Space,
                format!(
                    "<mpadded width=\"0\"><mphantom>{}</mphantom></mpadded>",
                    self.one_arg()?
                ),
            ),
            "boxed" | "fbox" => {
                let inside = if name == "boxed" {
                    self.one_arg()?
                } else {
                    let t = self.raw()?;
                    self.words(&t, "text")?.html
                };
                atom(
                    Class::Ord,
                    format!("<mrow style=\"border:1px solid;padding:0.25em\">{inside}</mrow>"),
                )
            }
            "textcolor" => {
                let model = self.bracket()?;
                let c = colour(model.as_deref(), &self.raw()?)?;
                let inside = self.one_arg()?;
                atom(
                    Class::Ord,
                    format!("<mrow style=\"color:{c}\">{inside}</mrow>"),
                )
            }
            "hspace" | "mspace" | "hskip" | "mskip" | "kern" | "mkern" => {
                if self.peek() == Some('*') {
                    self.at += 1;
                }
                let braced = self.next_sign() == Some('{');
                let w = if braced {
                    self.raw()?
                } else {
                    self.bare_length()
                };
                atom(Class::Space, space(length(&w)?))
            }
            "tag" => {
                let star = self.peek() == Some('*');
                self.at += usize::from(star);
                let t = self.raw()?;
                let words = self.words(&t, "text")?.html;
                let (l, r) = if star { ("", "") } else { ("(", ")") };
                atom(
                    Class::Space,
                    format!(
                        "<mrow>{}<mtext>{l}</mtext>{words}<mtext>{r}</mtext></mrow>",
                        space(2.0)
                    ),
                )
            }
            "substack" => {
                let t = self.raw()?;
                let rows = self.apart(&t, |r| r.rows(None))?;
                atom(Class::Ord, table(rows, Columns::Centred, "", "0"))
            }
            "begin" => return self.environment().map(Some),
            "rm" | "bf" | "it" | "cal" | "sf" | "tt" | "bfseries" => {
                self.font = Some(match name {
                    "rm" => Font::Upright,
                    "it" => Font::Italic,
                    "cal" => Font::Script,
                    "sf" => Font::Sans,
                    "tt" => Font::Mono,
                    _ => Font::Bold,
                });
                return Ok(None);
            }
            "newcommand"
            | "renewcommand"
            | "providecommand"
            | "def"
            | "gdef"
            | "DeclareMathOperator" => {
                self.define(name)?;
                return Ok(None);
            }
            _ => return Err(Unknown),
        })
    }

    /// `\bigl` and the like: what they make of the sign, and its height.
    fn big(name: &str) -> Option<(Class, f32)> {
        let (size, class) = match name.char_indices().next_back()? {
            (i, 'l') => (&name[..i], Class::Open),
            (i, 'r') => (&name[..i], Class::Close),
            (i, 'm') => (&name[..i], Class::Rel),
            _ => (name, Class::Ord),
        };
        let em = match size {
            "big" => 1.2,
            "Big" => 1.8,
            "bigg" => 2.4,
            "Bigg" => 3.0,
            _ => return None,
        };
        Some((class, em))
    }

    /// The length after `\kern`, without braces.
    fn bare_length(&mut self) -> String {
        let start = self.at;
        while self
            .peek()
            .is_some_and(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | ' '))
        {
            self.at += 1;
        }
        self.at = (self.at + 2).min(self.src.len());
        self.src[start..self.at].iter().collect()
    }

    /// The sign after `\left`, `\big`…; empty for `.`.
    fn fence(&mut self) -> Res<String> {
        let c = self.next_sign().ok_or(Unknown)?;
        if c == '\\' {
            let (name, end) = self.command_at(self.at).ok_or(Unknown)?;
            self.at = end;
            let arrow = || find(RELATIONS, &name).filter(|_| name.ends_with("arrow"));
            let sign = find(OPENING, &name)
                .or_else(|| find(CLOSING, &name))
                .or_else(|| find(BARS, &name))
                .or_else(arrow)
                .or_else(|| (name == "backslash").then_some("\\"));
            return sign.map(str::to_owned).ok_or(Unknown);
        }
        self.at += 1;
        match c {
            '.' => Ok(String::new()),
            '<' => Ok("⟨".into()),
            '>' => Ok("⟩".into()),
            c if "()[]|/⟨⟩⌊⌋⌈⌉‖".contains(c) => Ok(c.into()),
            _ => Err(Unknown),
        }
    }

    /// The words of `\text{…}`, which may hold formulas again.
    fn words(&mut self, text: &str, name: &str) -> Res<Atom> {
        let style = match name {
            "textbf" => " style=\"font-weight:bold\"",
            "textit" | "emph" => " style=\"font-style:italic\"",
            "texttt" => " style=\"font-family:monospace\"",
            "textsf" => " style=\"font-family:sans-serif\"",
            _ => "",
        };
        let mut out = String::new();
        let mut word = String::new();
        let flush = |word: &mut String, out: &mut String| {
            if !word.is_empty() {
                out.push_str(&format!("<mtext{style}>{}</mtext>", esc(word)));
                word.clear();
            }
        };
        let mut rest = text;
        while let Some(c) = rest.chars().next() {
            rest = &rest[c.len_utf8()..];
            match c {
                '$' => {
                    let (inside, after) = rest.split_once('$').ok_or(Unknown)?;
                    flush(&mut word, &mut out);
                    self.deeper()?;
                    out.push_str(&row(self.inner(inside)?, false));
                    self.depth -= 1;
                    rest = after;
                }
                '\\' => {
                    let n = rest.chars().next().ok_or(Unknown)?;
                    if !" ,;:%#&$_{}".contains(n) {
                        return Err(Unknown);
                    }
                    rest = &rest[1..];
                    word.push(if " ,;:".contains(n) { '\u{a0}' } else { n });
                }
                '{' | '}' => {}
                // Spaces at the ends would be lost.
                c if c.is_whitespace() || c == '~' => word.push('\u{a0}'),
                c => word.push(c),
            }
        }
        flush(&mut word, &mut out);
        Ok(atom(Class::Ord, format!("<mrow>{out}</mrow>")))
    }

    /// Runs `f` over `text` alone.
    fn apart<T>(&mut self, text: &str, f: impl FnOnce(&mut Self) -> Res<T>) -> Res<T> {
        let rest = std::mem::replace(&mut self.src, text.chars().collect());
        let at = std::mem::take(&mut self.at);
        let r = f(self);
        let whole = self.at >= self.src.len();
        self.src = rest;
        self.at = at;
        r.and_then(|r| if whole { Ok(r) } else { Err(Unknown) })
    }

    /// The rows of a table, to `\end{name}` or the end of the text: their cells, and
    /// whether there is a line above.
    fn rows(&mut self, name: Option<&str>) -> Res<Vec<(Vec<Vec<Atom>>, bool)>> {
        let mut rows = Vec::new();
        let mut cells = Vec::new();
        let mut lined = false;
        loop {
            while let Some((n, end)) = self.next_command()
                && matches!(
                    n.as_str(),
                    "hline" | "hdashline" | "toprule" | "midrule" | "bottomrule"
                )
                && cells.is_empty()
            {
                self.at = end;
                lined = true;
            }
            cells.push(self.list()?);
            if rows.len() + cells.len() > 4096 {
                return Err(Unknown);
            }
            if self.take('&') {
                continue;
            }
            let full = std::mem::take(&mut cells);
            if self.newline()? {
                rows.push((full, std::mem::take(&mut lined)));
                continue;
            }
            // The break after the last row does not make another.
            if lined || rows.is_empty() || full.len() > 1 || !full[0].is_empty() {
                rows.push((full, lined));
            }
            match (self.next_command(), name) {
                (Some((n, end)), Some(name)) if n == "end" => {
                    self.at = end;
                    return if self.raw()? == name {
                        Ok(rows)
                    } else {
                        Err(Unknown)
                    };
                }
                (None, None) if self.next_sign().is_none() => return Ok(rows),
                _ => return Err(Unknown),
            }
        }
    }

    fn environment(&mut self) -> Res<Atom> {
        let name = self.raw()?;
        let plain = name.trim_end_matches('*');
        let mut columns: Vec<(bool, &str)> = Vec::new();
        if matches!(plain, "array" | "subarray") {
            self.bracket()?;
            let spec = self.raw()?;
            let mut line = false;
            for c in spec.chars() {
                match c {
                    '|' => line = true,
                    'l' | 'c' | 'r' => {
                        let side = match c {
                            'l' => "left",
                            'r' => "right",
                            _ => "center",
                        };
                        columns.push((std::mem::take(&mut line), side));
                    }
                    ' ' | ':' => {}
                    _ => return Err(Unknown),
                }
            }
            if line {
                // A line at the right end is drawn by an empty column.
                columns.push((true, "end"));
            }
        } else if matches!(plain, "alignat" | "alignedat") {
            self.raw()?;
        } else if matches!(plain, "aligned" | "gathered" | "split") {
            self.bracket()?;
        }
        let rows = self.rows(Some(&name))?;
        let show = "displaystyle=\"true\"";
        Ok(match plain {
            "matrix" => between("", &table(rows, Columns::Centred, "", "0.25em 0.5em"), ""),
            "smallmatrix" => {
                let t = table(rows, Columns::Centred, "scriptlevel=\"1\"", "0.1em 0.3em");
                between("", &t, "")
            }
            "pmatrix" | "bmatrix" | "Bmatrix" | "vmatrix" | "Vmatrix" => {
                let (l, r) = match plain.as_bytes()[0] {
                    b'p' => ("(", ")"),
                    b'b' => ("[", "]"),
                    b'B' => ("{", "}"),
                    b'v' => ("|", "|"),
                    _ => ("‖", "‖"),
                };
                between(l, &table(rows, Columns::Centred, "", "0.25em 0.5em"), r)
            }
            "cases" | "dcases" | "rcases" | "drcases" => {
                let how = if plain.starts_with('d') { show } else { "" };
                let t = table(rows, Columns::Left, how, "0.25em 0.5em");
                if plain.contains("rcases") {
                    between("", &t, "}")
                } else {
                    between("{", &t, "")
                }
            }
            "aligned" | "align" | "alignat" | "alignedat" | "split" | "eqnarray" | "flalign" => {
                atom(Class::Ord, table(rows, Columns::Aligned, show, "0.3em 0"))
            }
            "gathered" | "gather" | "multline" | "equation" | "displaymath" | "math" => {
                atom(Class::Ord, table(rows, Columns::Centred, show, "0.3em 0"))
            }
            "array" | "subarray" => atom(Class::Ord, array(rows, &columns)),
            _ => return Err(Unknown),
        })
    }

    /// `\newcommand{\name}[2][usual]{body}`, `\def\name#1{body}`,
    /// `\DeclareMathOperator{\name}{words}`.
    fn define(&mut self, how: &str) -> Res<()> {
        let star = self.peek() == Some('*');
        self.at += usize::from(star);
        let name = self.raw()?;
        let name = name.trim().strip_prefix('\\').ok_or(Unknown)?.to_owned();
        let mut args = 0;
        let mut usual = None;
        if matches!(how, "def" | "gdef") {
            while self.peek() == Some('#') {
                self.at += 2;
                args += 1;
            }
        } else if how != "DeclareMathOperator"
            && let Some(n) = self.bracket()?
        {
            args = n.trim().parse().map_err(|_| Unknown)?;
            usual = self.bracket()?;
        }
        let mut body = self.raw()?;
        if how == "DeclareMathOperator" {
            let star = if star { "*" } else { "" };
            body = format!("\\operatorname{star}{{{body}}}");
        }
        if args > 9 || self.macros.len() >= MAX_MACROS {
            return Err(Unknown);
        }
        // One that is there already is not provided again.
        if how != "providecommand" || !self.macros.contains_key(&name) {
            self.macros.insert(name, Macro { args, usual, body });
        }
        Ok(())
    }

    /// Puts the body of a macro, its arguments filled in, where it was called.
    fn expand(&mut self, m: &Macro) -> Res<()> {
        self.calls += 1;
        if self.calls > MAX_CALLS {
            return Err(Unknown);
        }
        let mut args = Vec::new();
        for i in 0..m.args {
            let given = if i == 0 && m.usual.is_some() {
                self.bracket()?.or_else(|| m.usual.clone())
            } else {
                Some(self.raw()?)
            };
            args.push(given.unwrap_or_default());
        }
        let mut out = String::new();
        let mut body = m.body.chars();
        while let Some(c) = body.next() {
            if c != '#' {
                out.push(c);
                continue;
            }
            let n = body.next().and_then(|d| d.to_digit(10)).ok_or(Unknown)?;
            let a = (n as usize).checked_sub(1).and_then(|n| args.get(n));
            out.push_str(a.ok_or(Unknown)?);
        }
        // A command at its end does not run into the letter after the call.
        if out.ends_with(|c: char| c.is_ascii_alphabetic()) && out.contains('\\') {
            out.push(' ');
        }
        if self.src.len() + out.len() > MAX_LEN {
            return Err(Unknown);
        }
        self.src.splice(..self.at, out.chars());
        self.at = 0;
        Ok(())
    }
}

fn function(name: &str, limits: bool) -> Atom {
    let html = if limits {
        format!("<mo movablelimits=\"true\"{MARK}>{name}</mo>")
    } else {
        format!("<mi>{name}</mi>")
    };
    atom(Class::Op { limits }, html)
}

fn fraction(above: &str, below: &str) -> String {
    format!("<mfrac>{above}{below}</mfrac>")
}

/// A fraction without its line.
fn stacked(above: &str, below: &str) -> String {
    format!("<mfrac linethickness=\"0\">{above}{below}</mfrac>")
}

/// A line over or under all of `inside`.
fn line(inside: &str, side: &str) -> String {
    format!("<mrow style=\"border-{side}:0.06em solid;padding-{side}:0.12em\">{inside}</mrow>")
}

/// `inside` between two signs as tall as it.
fn between(open: &str, inside: &str, close: &str) -> Atom {
    let sign = |s: &str, form: &str| {
        if s.is_empty() {
            return String::new();
        }
        format!(
            "<mo form=\"{form}\" stretchy=\"true\" fence=\"true\" lspace=\"0\" rspace=\"0\">{}</mo>",
            esc(s)
        )
    };
    let (l, r) = (sign(open, "prefix"), sign(close, "postfix"));
    atom(Class::Ord, format!("<mrow>{l}{inside}{r}</mrow>"))
}

type Rows = Vec<(Vec<Vec<Atom>>, bool)>;

fn table(rows: Rows, set: Columns, how: &str, room: &str) -> String {
    let mut out = format!("<mtable {how}>");
    for (cells, _) in rows {
        out.push_str("<mtr>");
        for (i, cell) in cells.into_iter().enumerate() {
            let (side, pad) = match set {
                Columns::Centred => ("center", format!("padding:{room}")),
                Columns::Left => ("left", format!("padding:{room}")),
                // The pairs stand apart, their halves do not.
                Columns::Aligned if i % 2 == 1 => ("left", format!("padding:{room}")),
                Columns::Aligned if i > 0 => ("right", "padding:0.3em 0 0.3em 2em".into()),
                Columns::Aligned => ("right", format!("padding:{room}")),
            };
            let after = set == Columns::Aligned && i % 2 == 1;
            let inside = spaced(cell, false, after);
            let inside: String = inside.into_iter().map(|(_, h)| h).collect();
            out.push_str(&format!(
                "<mtd style=\"text-align:{side};{pad}\"><mrow>{inside}</mrow></mtd>"
            ));
        }
        out.push_str("</mtr>");
    }
    out.push_str("</mtable>");
    out
}

/// `array`, whose columns say how they are set and where the lines are.
fn array(rows: Rows, columns: &[(bool, &str)]) -> String {
    let mut out = String::from("<mtable>");
    let wide = rows.iter().map(|r| r.0.len()).max().unwrap_or(0);
    let last = rows.len().saturating_sub(1);
    for (y, (mut cells, lined)) in rows.into_iter().enumerate() {
        // A line below the last row comes as an empty one.
        let bare = y == last && lined && cells.iter().all(Vec::is_empty);
        cells.resize_with(wide, Vec::new);
        if columns.last().is_some_and(|c| c.1 == "end") {
            cells.push(Vec::new());
        }
        out.push_str("<mtr>");
        for (i, cell) in cells.into_iter().enumerate() {
            let (left, side) = columns.get(i).copied().unwrap_or((false, "center"));
            let end = side == "end";
            let mut style = format!("text-align:{}", if end { "left" } else { side });
            style.push_str(if bare || end {
                ";padding:0"
            } else {
                ";padding:0.25em 0.5em"
            });
            if left {
                style.push_str(";border-left:0.06em solid");
            }
            if lined && !end {
                style.push_str(";border-top:0.06em solid");
            }
            let inside = row(cell, false);
            out.push_str(&format!("<mtd style=\"{style}\">{inside}</mtd>"));
        }
        out.push_str("</mtr>");
    }
    out.push_str("</mtable>");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tex(s: &str) -> Option<String> {
        Tex::default().convert(s, true)
    }

    /// Without the wrapping, the namespaces and the spaces.
    fn bare(s: &str) -> String {
        let h = tex(s).unwrap_or_else(|| panic!("{s}"));
        let mut out = String::new();
        let mut rest = h.as_str();
        while let Some(i) = rest.find('<') {
            out.push_str(&rest[..i]);
            let end = i + rest[i..].find('>').unwrap();
            let tag = &rest[i + 1..end];
            let name = tag.split(' ').next().unwrap();
            if !matches!(name, "math" | "/math" | "mspace") {
                out.push_str(&format!("<{name}>"));
            }
            rest = &rest[end + 1..];
        }
        out + rest
    }

    #[test]
    fn formulas_become_mathml() {
        for (tex, want) in [
            ("a^2", "<msup><mi>a</mi><mn>2</mn></msup>"),
            (
                "x_{i}^10",
                "<mrow><msubsup><mi>x</mi><mi>i</mi><mn>1</mn></msubsup><mn>0</mn></mrow>",
            ),
            ("\\frac12", "<mfrac><mn>1</mn><mn>2</mn></mfrac>"),
            ("\\sqrt[3]{x}", "<mroot><mi>x</mi><mn>3</mn></mroot>"),
            ("{a \\over b}", "<mfrac><mi>a</mi><mi>b</mi></mfrac>"),
            (
                "\\alpha\\le\\Omega",
                "<mrow><mi>α</mi><mo>≤</mo><mi>Ω</mi></mrow>",
            ),
            ("\\mathbb{R}", "<mi>ℝ</mi>"),
            ("\\mathrm{kg}", "<mi>kg</mi>"),
            ("f''", "<msup><mi>f</mi><mo>″</mo></msup>"),
            ("\\not=", "<mo>=\u{338}</mo>"),
            ("3.14", "<mn>3.14</mn>"),
            (
                "\\text{若 $x$}",
                "<mrow><mtext>若\u{a0}</mtext><mi>x</mi></mrow>",
            ),
            (
                "\\sum_{i=1}^n i",
                "<mrow><munderover><mo>∑</mo><mrow><mi>i</mi><mo>=</mo><mn>1</mn></mrow><mi>n</mi></munderover><mi>i</mi></mrow>",
            ),
            ("\\left\\{x\\right.", "<mrow><mo>{</mo><mi>x</mi></mrow>"),
            (
                "\\begin{pmatrix}a&b\\\\c&d\\\\\\end{pmatrix}",
                "<mrow><mo>(</mo><mtable><mtr><mtd><mrow><mi>a</mi></mrow></mtd><mtd><mrow><mi>b</mi></mrow></mtd></mtr><mtr><mtd><mrow><mi>c</mi></mrow></mtd><mtd><mrow><mi>d</mi></mrow></mtd></mtr></mtable><mo>)</mo></mrow>",
            ),
        ] {
            assert_eq!(bare(tex), want, "{tex}");
        }
    }

    #[test]
    fn signs_are_spaced_by_what_they_do() {
        let h = tex("a-b=-c").unwrap();
        let sides: Vec<&str> = h
            .split("lspace=\"")
            .skip(1)
            .map(|s| s.split('"').next().unwrap())
            .collect();
        assert_eq!(sides, ["0.2222em", "0.2778em", "0"]);
        assert!(!h.contains(MARK));
        // In a script there is no room.
        assert!(!tex("x^{a=b}").unwrap().contains("0.2778em"));
    }

    #[test]
    fn long_ones_can_break() {
        let h = Tex::default().convert("f(a+b) = c + d", false).unwrap();
        assert_eq!(h.matches("<math ").count(), 3, "{h}");
        assert!(!h.contains("display="));
    }

    #[test]
    fn macros_last_for_the_document() {
        let mut t = Tex::default();
        assert_eq!(
            t.convert(
                "\\newcommand{\\R}{\\mathbb{R}}\\newcommand{\\norm}[2][2]{\\|#2\\|_{#1}}",
                true
            )
            .as_deref(),
            Some("")
        );
        let h = t.convert("x\\in\\R^n, \\norm{x}", true).unwrap();
        assert!(
            h.contains("<msup><mi mathvariant=\"normal\">ℝ</mi><mi>n</mi></msup>"),
            "{h}"
        );
        assert!(h.contains("<mn>2</mn></msub>"), "{h}");
        assert!(
            t.convert(
                "\\DeclareMathOperator*{\\esssup}{ess\\,sup}\\esssup_x f",
                true
            )
            .is_some()
        );
        // One that calls itself ends.
        assert!(t.convert("\\def\\a{\\a\\a}\\a", true).is_none());
        assert!(t.convert("\\def\\b{x\\b}\\b", true).is_none());
    }

    #[test]
    fn what_is_not_known_is_not_guessed() {
        for s in [
            "\\foo{x}",
            "a & b",
            "{x",
            "x}",
            "\\frac{1}",
            "x^a^b",
            "\\left( x",
            "\\begin{foo}x\\end{foo}",
            "\\begin{matrix}x\\end{pmatrix}",
            "\\text{\\foo}",
            "\\",
            "\\textcolor{red;x}{a}",
        ] {
            assert!(tex(s).is_none(), "{s}");
        }
        let deep = "{".repeat(100_000) + &"}".repeat(100_000);
        assert!(tex(&deep).is_none());
        assert!(tex(&"\\sqrt".repeat(20_000)).is_none());
    }

    #[test]
    fn everyday_formulas_are_all_known() {
        for s in [
            r"\int_{-\infty}^{\infty} e^{-x^2}\,dx = \sqrt{\pi}",
            r"\lim_{x\to 0}\frac{\sin x}{x}=1",
            r"\begin{aligned} a &= b + c \\[4pt] &= d \end{aligned}",
            r"|x| = \begin{cases} x & \text{if } x \ge 0 \\ -x & \text{otherwise} \end{cases}",
            r"\nabla\times\vec{\mathbf{B}} - \frac1c\frac{\partial\vec{\mathbf{E}}}{\partial t}",
            r"P(A\mid B)=\dfrac{P(B\mid A)\,P(A)}{P(B)} \tag{1}",
            r"\hat{y} = \operatorname*{arg\,max}_{y} \overline{ab} \underbrace{x+y}_{n}",
            r"A \xrightarrow[k_2]{k_1} B \iff C \quad \forall n \in \mathbb{N}",
            r"\left. \frac{df}{dx} \right|_{x=0} \bigl(a\bigr) \color{red} z",
            r"\begin{array}{c|cc} a & b & c \\ \hline 1 & 2 & 3 \end{array}",
            r"a \equiv b \pmod{n}, \binom{n}{k}, n! \not\in S % done",
            r"\sum\limits_{\substack{0<i<m\\0<j<n}} P(i,j) \ldots \{1, 2\}",
        ] {
            assert!(tex(s).is_some(), "{s}");
        }
    }
}
