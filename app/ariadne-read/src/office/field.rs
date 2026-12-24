//! Word 的 `EQ` 域：公式编辑器出现以前写分数、根号、带圈字和注音的办法。

use std::iter::Peekable;
use std::str::Chars;

use super::xml::escape;

/// 公式的一块。
#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    Text(String),
    Fraction(Vec<Part>, Vec<Part>),
    /// 次数、被开方的。
    Root(Vec<Part>, Vec<Part>),
    /// 往上挪几点；写明了的字号（点）。
    Shift(f64, Option<f64>, Vec<Part>),
    Stack(Vec<Vec<Part>>),
    /// 几个字叠在一起，左右怎么对齐。
    Over(&'static str, Vec<Vec<Part>>),
    /// 上、右、下、左哪边有线。
    Boxed([bool; 4], Vec<Part>),
    Fence(String, String, Vec<Part>),
    /// 几列、怎么对齐。
    Grid(usize, &'static str, Vec<Vec<Part>>),
    /// 求和、积分：符号、下限、上限、内容。
    Big(String, Vec<Part>, Vec<Part>, Vec<Part>),
}

/// 读域的代码（`EQ` 开头）。
pub fn read(code: &str) -> Vec<Part> {
    let code = code.trim();
    let code = code
        .get(..2)
        .filter(|c| c.eq_ignore_ascii_case("eq"))
        .map_or(code, |_| &code[2..]);
    let mut r = Reader {
        it: code.chars().peekable(),
        size: None,
        deep: 0,
    };
    let mut out = Vec::new();
    while r.it.peek().is_some() {
        out.extend(r.row(false));
        // 多出来的括号、逗号照写。
        if let Some(c) = r.it.next() {
            out.push(Part::Text(c.into()));
        }
    }
    trim(out)
}

struct Reader<'a> {
    it: Peekable<Chars<'a>>,
    size: Option<f64>,
    deep: u32,
}

/// 去掉两头的空格。
fn trim(mut v: Vec<Part>) -> Vec<Part> {
    if let Some(Part::Text(t)) = v.first_mut() {
        *t = t.trim_start().into();
    }
    if let Some(Part::Text(t)) = v.last_mut() {
        *t = t.trim_end().into();
    }
    v.retain(|p| !matches!(p, Part::Text(t) if t.is_empty()));
    v
}

impl Reader<'_> {
    fn space(&mut self) {
        while self.it.next_if(|c| *c == ' ').is_some() {}
    }

    /// 读到分隔的逗号或右括号为止；`inside` 是在括号里。
    fn row(&mut self, inside: bool) -> Vec<Part> {
        let mut out = Vec::new();
        let mut text = String::new();
        let mut open = 0;
        while let Some(&c) = self.it.peek() {
            match c {
                ',' | ';' if inside && open == 0 => break,
                ')' if open == 0 => {
                    if inside {
                        break;
                    }
                    self.it.next();
                    text.push(')');
                }
                '(' | ')' => {
                    self.it.next();
                    open += if c == '(' { 1 } else { -1 };
                    text.push(c);
                }
                '\\' => {
                    self.it.next();
                    match self.it.peek().copied() {
                        Some('*') => {
                            self.it.next();
                            self.format();
                        }
                        Some(k) if k.is_ascii_alphabetic() && self.deep < 20 => {
                            self.it.next();
                            if !text.trim().is_empty() {
                                out.push(Part::Text(std::mem::take(&mut text)));
                            }
                            text.clear();
                            self.deep += 1;
                            self.command(k.to_ascii_lowercase(), &mut out);
                            self.deep -= 1;
                        }
                        Some(k) => {
                            self.it.next();
                            text.push(k);
                        }
                        None => {}
                    }
                }
                _ => {
                    self.it.next();
                    text.push(c);
                }
            }
        }
        out.push(Part::Text(text));
        out
    }

    /// `\* jc0`、`\* "Font:…"`、`\* hps10`：只有字号有用。
    fn format(&mut self) {
        self.space();
        let mut word = String::new();
        if self.it.next_if_eq(&'"').is_some() {
            while self.it.next().is_some_and(|c| c != '"') {}
        } else {
            while let Some(c) = self.it.next_if(|c| !c.is_whitespace() && *c != '\\') {
                word.push(c);
            }
        }
        if let Some(n) = word.strip_prefix("hps").and_then(|n| n.parse::<f64>().ok()) {
            self.size = Some(n / 2.0);
        }
        self.space();
    }

    fn args(&mut self) -> Vec<Vec<Part>> {
        let mut out = Vec::new();
        self.space();
        if self.it.next_if_eq(&'(').is_none() {
            return out;
        }
        loop {
            out.push(trim(self.row(true)));
            match self.it.next() {
                Some(',' | ';') => {}
                _ => return out,
            }
        }
    }

    /// 命令后面跟着的一个选项：名字和数。
    fn option(&mut self) -> Option<(String, f64)> {
        self.space();
        let mut ahead = self.it.clone();
        if ahead.next() != Some('\\')
            || !ahead.next()?.is_ascii_alphabetic()
            || !ahead.next()?.is_ascii_alphabetic()
        {
            return None;
        }
        self.it.next();
        let name: String = [self.it.next()?, self.it.next()?]
            .iter()
            .collect::<String>()
            .to_ascii_lowercase();
        self.space();
        let mut n = String::new();
        while let Some(c) = self
            .it
            .next_if(|c| c.is_ascii_digit() || matches!(c, '-' | '.'))
        {
            n.push(c);
        }
        Some((name, n.parse().unwrap_or(0.0)))
    }

    /// 选项指定的一个字符，前面带着反斜杠。
    fn sign(&mut self) -> String {
        self.space();
        self.it.next_if_eq(&'\\');
        self.it.next().map(String::from).unwrap_or_default()
    }

    fn command(&mut self, k: char, out: &mut Vec<Part>) {
        let mut align = "center";
        let (mut columns, mut sides) = (1, [false; 4]);
        let mut fences: Option<(String, String)> = None;
        let mut big = "∫".to_owned();
        let mut moved = false;
        if k == 'a' {
            align = "start";
        }
        while let Some((name, n)) = self.option() {
            match (k, &*name) {
                (_, "al") => align = "start",
                (_, "ac") => align = "center",
                (_, "ar") => align = "end",
                ('a', "co") => columns = (n as usize).clamp(1, 60),
                ('x', "to") => sides[0] = true,
                ('x', "ri") => sides[1] = true,
                ('x', "bo") => sides[2] = true,
                ('x', "le") => sides[3] = true,
                ('i', "su") => big = "∑".into(),
                ('i', "pr") => big = "∏".into(),
                ('i', "fc" | "vc") => big = self.sign(),
                ('b', "lc") => fences.get_or_insert_default().0 = self.sign(),
                ('b', "rc") => fences.get_or_insert_default().1 = self.sign(),
                ('b', "bc") => {
                    let c = self.sign();
                    let other = match &*c {
                        "(" => ")",
                        "[" => "]",
                        "{" => "}",
                        "<" => ">",
                        c => c,
                    };
                    fences = Some((c.clone(), other.into()));
                }
                ('s', "up" | "do") => {
                    let n = if n == 0.0 { 2.0 } else { n };
                    let x = self.args().into_iter().next().unwrap_or_default();
                    out.push(Part::Shift(if name == "up" { n } else { -n }, self.size, x));
                    moved = true;
                }
                ('s', _) => {
                    let _ = self.args();
                }
                _ => {}
            }
        }
        if moved {
            return;
        }
        let mut args = self.args().into_iter();
        let mut next = || args.next().unwrap_or_default();
        out.push(match k {
            'f' => Part::Fraction(next(), next()),
            'r' => {
                let (a, b) = (next(), next());
                // 只写了一个的，是平方根。
                if b.is_empty() {
                    Part::Root(b, a)
                } else {
                    Part::Root(a, b)
                }
            }
            's' => Part::Stack(args.collect()),
            'o' => Part::Over(align, args.collect()),
            'x' => Part::Boxed(
                if sides == [false; 4] {
                    [true; 4]
                } else {
                    sides
                },
                next(),
            ),
            'b' => {
                let (a, b) = fences.unwrap_or_else(|| ("(".into(), ")".into()));
                Part::Fence(a, b, next())
            }
            'a' => Part::Grid(columns, align, args.collect()),
            'i' => Part::Big(big, next(), next(), next()),
            _ => {
                let mut list = args.collect::<Vec<_>>().into_iter();
                out.extend(list.next().unwrap_or_default());
                for x in list {
                    out.push(Part::Text(",".into()));
                    out.extend(x);
                }
                return;
            }
        });
    }
}

/// 写成网页；`text` 写普通的文字，`size` 是这一段的字号（点）。
pub fn to_html(list: &[Part], size: f64, text: &mut dyn FnMut(&str) -> String) -> String {
    list.iter().map(|p| one(p, size, text)).collect()
}

fn one(p: &Part, size: f64, text: &mut dyn FnMut(&str) -> String) -> String {
    let mut row = |v: &[Part]| to_html(v, size, text);
    let cells = |list: &[Vec<Part>], row: &mut dyn FnMut(&[Part]) -> String| -> String {
        list.iter()
            .map(|x| format!("<span>{}</span>", row(x)))
            .collect()
    };
    let small = |s: String, k: f64| format!(r#"<span style="zoom:{k:.2}">{s}</span>"#);
    let mt = |s: String| format!(r#"<mtext class="mt">{s}</mtext>"#);
    let sign = |s: &str| {
        let s = if s.trim().is_empty() {
            String::new()
        } else {
            escape(s)
        };
        format!(r#"<mo stretchy="true" fence="true">{s}</mo>"#)
    };
    match p {
        Part::Text(t) => text(t),
        Part::Fraction(a, b) => format!("<math><mfrac>{}{}</mfrac></math>", mt(row(a)), mt(row(b))),
        Part::Root(n, x) if n.is_empty() => format!("<math><msqrt>{}</msqrt></math>", mt(row(x))),
        Part::Root(n, x) => format!(
            "<math><mroot>{}{}</mroot></math>",
            mt(row(x)),
            mt(small(row(n), 0.6))
        ),
        Part::Shift(up, own, x) => {
            let k = own.map_or(1.0, |s| (s / size).clamp(0.1, 4.0));
            // 缩放也管着距离，先除回来。
            format!(
                r#"<span class="mt" style="position:relative;top:{:.2}pt;zoom:{k:.2}">{}</span>"#,
                -up / k,
                row(x)
            )
        }
        Part::Stack(list) => format!(r#"<span class="mt st">{}</span>"#, cells(list, &mut row)),
        Part::Over(align, list) => {
            format!(
                r#"<span class="mt over" style="justify-items:{align}">{}</span>"#,
                cells(list, &mut row)
            )
        }
        Part::Boxed(sides, x) => {
            let line = |i: usize| if sides[i] { ".5pt" } else { "0" };
            format!(
                r#"<span class="mt bx" style="border-width:{} {} {} {}">{}</span>"#,
                line(0),
                line(1),
                line(2),
                line(3),
                row(x)
            )
        }
        Part::Fence(a, b, x) => format!(
            "<math><mrow>{}{}{}</mrow></math>",
            sign(a),
            mt(row(x)),
            sign(b)
        ),
        Part::Grid(columns, align, list) => format!(
            r#"<span class="mt ar" style="grid-template-columns:repeat({columns},auto);justify-items:{align}">{}</span>"#,
            cells(list, &mut row)
        ),
        Part::Big(s, below, above, x) => {
            let (below, above) = (mt(small(row(below), 0.65)), mt(small(row(above), 0.65)));
            let tag = if s == "∫" { "msubsup" } else { "munderover" };
            format!(
                r#"<math displaystyle="true"><mrow><{tag}><mo largeop="true" movablelimits="false">{}</mo>{below}{above}</{tag}>{}</mrow></math>"#,
                escape(s),
                mt(row(x))
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> Vec<Part> {
        vec![Part::Text(s.into())]
    }

    #[test]
    fn fractions_and_roots() {
        assert_eq!(read(r"EQ \f(1,2)"), [Part::Fraction(t("1"), t("2"))]);
        assert_eq!(
            read(r"eq x=\r(3,\f(a,b))"),
            [
                Part::Text("x=".into()),
                Part::Root(t("3"), vec![Part::Fraction(t("a"), t("b"))])
            ]
        );
        assert_eq!(read(r"EQ \r(,x)"), [Part::Root(vec![], t("x"))]);
        assert_eq!(
            read(r"EQ \f(f(x\,y),2)"),
            [Part::Fraction(t("f(x,y)"), t("2"))]
        );
    }

    #[test]
    fn reading_aid() {
        let v = read(r#"EQ \* jc2 \* "Font:MS Mincho" \* hps10 \o\ad(\s\up 9(かん),漢)"#);
        assert_eq!(
            v,
            [Part::Over(
                "center",
                vec![vec![Part::Shift(9.0, Some(5.0), t("かん"))], t("漢")]
            )]
        );
    }

    #[test]
    fn sums_and_braces() {
        assert_eq!(
            read(r"EQ \i\su(i=1,n,i)"),
            [Part::Big("∑".into(), t("i=1"), t("n"), t("i"))]
        );
        let v = read(r"EQ \b\lc\{(\a\al\co1(x=1,y=2))");
        assert_eq!(
            v,
            [Part::Fence(
                "{".into(),
                String::new(),
                vec![Part::Grid(1, "start", vec![t("x=1"), t("y=2")])]
            )]
        );
    }

    #[test]
    fn broken_code_ends() {
        for s in [r"EQ \f(1", r"EQ \o(\s\up(", r"EQ ))", r"EQ \", r"EQ \b\lc\"] {
            let _ = to_html(&read(s), 10.0, &mut |t| t.into());
        }
    }
}
