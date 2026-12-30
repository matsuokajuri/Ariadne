//! 算法：algorithmic、algpseudocode 和 algorithm2e 的几种写法，一步一行。

use std::fmt::Write;

use super::expand::{maybe, must, skip, word};
use super::{Block, Latex};

/// 开头的命令写成什么词；里面的步骤缩进几格：自己之前退几格、之后进几格。
fn step(name: &str) -> Option<(&'static str, &'static str, i32, i32)> {
    Some(match name {
        "state" | "statex" => ("", "", 0, 0),
        "require" => ("Require:", "", 0, 0),
        "ensure" => ("Ensure:", "", 0, 0),
        "input" => ("Input:", "", 0, 0),
        "output" => ("Output:", "", 0, 0),
        "if" => ("if", "then", 0, 1),
        "elsif" => ("else if", "then", 1, 1),
        "else" => ("else", "", 1, 1),
        "endif" => ("end if", "", 1, 0),
        "for" => ("for", "do", 0, 1),
        "forall" => ("for all", "do", 0, 1),
        "endfor" => ("end for", "", 1, 0),
        "while" => ("while", "do", 0, 1),
        "endwhile" => ("end while", "", 1, 0),
        "loop" => ("loop", "", 0, 1),
        "endloop" => ("end loop", "", 1, 0),
        "repeat" => ("repeat", "", 0, 1),
        "until" => ("until", "", 1, 0),
        "procedure" => ("procedure", "", 0, 1),
        "endprocedure" => ("end procedure", "", 1, 0),
        "function" => ("function", "", 0, 1),
        "endfunction" => ("end function", "", 1, 0),
        _ => return None,
    })
}

fn line(n: Option<usize>, deep: i32, words: &str) -> String {
    let n = n.map_or(String::new(), |n| format!("{n}:"));
    format!(
        "<tr><td align=\"right\" style=\"border:none\">{n}</td>\
         <td style=\"border:none\">{}{words}</td></tr>\n",
        "\u{2003}".repeat(deep.clamp(0, 20) as usize)
    )
}

impl Latex<'_, '_> {
    /// `\State`、`\If{…}` 这样一步步写的。
    pub(super) fn steps(&mut self, s: &str) -> String {
        // 先切开：每一步从自己的命令起，到下一个为止。
        let mut parts: Vec<(&str, usize)> = Vec::new();
        let (mut i, mut deep) = (0, 0i32);
        while let Some(j) = memchr::memchr3(b'\\', b'{', b'}', &s.as_bytes()[i..]) {
            i += j;
            match s.as_bytes()[i] {
                b'{' => deep += 1,
                b'}' => deep -= 1,
                _ => {
                    let (name, n) = word(&s[i..]);
                    if deep <= 0 && step(&name.to_ascii_lowercase()).is_some() {
                        parts.push((name, i));
                    }
                    i += n;
                    continue;
                }
            }
            i += 1;
        }
        let mut out = String::from("<table style=\"border:none\">\n");
        let (mut n, mut level) = (0, 0i32);
        for (k, (name, from)) in parts.iter().enumerate() {
            let to = parts.get(k + 1).map_or(s.len(), |p| p.1);
            let low = name.to_ascii_lowercase();
            let Some((lead, tail, back, on)) = step(&low) else {
                continue;
            };
            let mut rest = &s[from + 1 + name.len()..to];
            if let Some((_, n)) = maybe(rest) {
                rest = &rest[n..];
            }
            let mut words = String::new();
            if !lead.is_empty() {
                let _ = write!(words, "<strong>{lead}</strong> ");
            }
            if matches!(&*low, "procedure" | "function") {
                let (what, a) = must(rest).unwrap_or(("", 0));
                let (args, b) = must(&rest[a..]).unwrap_or(("", 0));
                let what = self.inline(what);
                let args = self.inline(args);
                let _ = write!(words, "{what}({args})");
                rest = &rest[a + b..];
            } else if rest[skip(rest)..].starts_with('{') && !lead.is_empty() {
                let (what, a) = must(rest).unwrap_or(("", 0));
                words.push_str(&self.inline(what));
                rest = &rest[a..];
            }
            if !tail.is_empty() {
                let _ = write!(words, " <strong>{tail}</strong>");
            }
            let more = self.inline(rest);
            if !more.is_empty() {
                if !words.is_empty() && !words.ends_with(' ') {
                    words.push(' ');
                }
                words.push_str(&more);
            }
            level -= back;
            let counted = !matches!(&*low, "statex" | "require" | "ensure" | "input" | "output");
            n += usize::from(counted);
            self.mark = n.to_string();
            out.push_str(&line(counted.then_some(n), level, words.trim()));
            level += on;
        }
        out.push_str("</table>\n");
        out
    }

    /// algorithm2e：一步以 `\;` 结尾，`\If{条件}{里面的几步}`。
    pub(super) fn plain_steps(&mut self, s: &str, b: &mut Block) {
        let mut out = String::from("<table style=\"border:none\">\n");
        let mut n = 0;
        self.nested(s, 0, &mut n, &mut out, b);
        out.push_str("</table>\n");
        b.block(&out);
    }

    fn nested(&mut self, s: &str, deep: i32, n: &mut usize, out: &mut String, b: &mut Block) {
        let (mut i, mut from) = (0, 0);
        let mut words = String::new();
        let put = |this: &mut Self, words: &mut String, n: &mut usize, out: &mut String| {
            let made = this.inline(words);
            words.clear();
            if !made.is_empty() {
                *n += 1;
                out.push_str(&line(Some(*n), deep, &made));
            }
        };
        while let Some(j) = memchr::memchr2(b'\\', b'{', &s.as_bytes()[i..]) {
            i += j;
            if s[i..].starts_with('{') {
                i += must(&s[i..]).map_or(1, |g| g.1);
                continue;
            }
            let (name, used) = word(&s[i..]);
            let at = i + used;
            // 条件后面跟着几段步骤：开头、中间、收尾的词。
            let shape: Option<(&[&str], &str, bool)> = match name {
                "If" | "uIf" | "lIf" => Some((&["if"], "then", true)),
                "ElseIf" | "uElseIf" | "lElseIf" => Some((&["else if"], "then", true)),
                "Else" | "uElse" | "lElse" => Some((&["else"], "", false)),
                "eIf" | "leIf" => Some((&["if", "else"], "then", true)),
                "For" | "lFor" => Some((&["for"], "do", true)),
                "ForEach" | "lForEach" => Some((&["foreach"], "do", true)),
                "ForAll" | "lForAll" => Some((&["forall"], "do", true)),
                "While" | "lWhile" => Some((&["while"], "do", true)),
                "Repeat" | "lRepeat" => Some((&["repeat"], "until", true)),
                "Begin" => Some((&["begin"], "", false)),
                _ => None,
            };
            let told = match name {
                "KwIn" => Some("Input:"),
                "KwOut" => Some("Output:"),
                "KwData" => Some("Data:"),
                "KwResult" => Some("Result:"),
                _ => None,
            };
            if name == ";"
                || shape.is_some()
                || told.is_some()
                || matches!(name, "caption" | "label")
            {
                words.push_str(&s[from..i]);
                put(self, &mut words, n, out);
                from = at;
            }
            i = at;
            if let Some(t) = told {
                let (what, used) = must(&s[at..]).unwrap_or(("", 0));
                let what = self.inline(what);
                out.push_str(&line(None, deep, &format!("<strong>{t}</strong> {what}")));
                i += used;
                from = i;
            } else if matches!(name, "caption" | "label") {
                let used = must(&s[at..]).map_or(0, |a| a.1);
                self.run(&s[at - name.len() - 1..at + used], b);
                i += used;
                from = i;
            } else if let Some((heads, tail, asks)) = shape {
                if let Some((_, used)) = maybe(&s[i..]) {
                    i += used;
                }
                let mut what = String::new();
                if asks {
                    let (w, used) = must(&s[i..]).unwrap_or(("", 0));
                    what = self.inline(w);
                    i += used;
                }
                for (k, head) in heads.iter().enumerate() {
                    let (inner, used) = must(&s[i..]).unwrap_or(("", 0));
                    i += used;
                    let words = match (*head, k) {
                        ("repeat", _) => "<strong>repeat</strong>".to_owned(),
                        (h, 0) if asks => {
                            format!("<strong>{h}</strong> {what} <strong>{tail}</strong>")
                        }
                        (h, _) => format!("<strong>{h}</strong>"),
                    };
                    *n += 1;
                    out.push_str(&line(Some(*n), deep, &words));
                    if deep < 20 {
                        self.nested(inner, deep + 1, n, out, b);
                    }
                    if *head == "repeat" {
                        *n += 1;
                        let words = format!("<strong>until</strong> {what}");
                        out.push_str(&line(Some(*n), deep, &words));
                    }
                }
                from = i;
            }
        }
        words.push_str(&s[from..]);
        put(self, &mut words, n, out);
    }
}
