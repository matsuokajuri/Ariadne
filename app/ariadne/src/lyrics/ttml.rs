//! TTML：Apple Music 的歌词，和照着它写的。每行一个 `<p>`，每个词一个 `<span>`。
//! 怎么读照搬自 Lyriplume 的 `LrcParser.ParseTtml`，另外加上翻译、读音和注音。

use std::borrow::Cow;
use std::collections::HashMap;

use roxmltree::{Document, Error, Node};

use super::{Draft, Part};

type Xml<'a> = Node<'a, 'a>;

/// 不管命名空间，只看名字。
fn attr<'a>(n: Xml<'a>, name: &str) -> Option<&'a str> {
    n.attributes().find(|a| a.name() == name).map(|a| a.value())
}

/// 一秒多少帧、多少格，文件开头写着。
#[derive(Clone, Copy)]
struct Clock {
    frames: f64,
    ticks: f64,
}

impl Clock {
    fn of(root: Xml) -> Clock {
        let n = |name| attr(root, name).and_then(|v| v.trim().parse::<f64>().ok());
        let frames = n("frameRate").filter(|f| *f > 0.0);
        Clock {
            frames: frames.unwrap_or(30.0),
            ticks: n("tickRate").filter(|t| *t > 0.0).unwrap_or(1.0),
        }
    }

    /// `12.3`、`12.3s`、`1:02.3`、`1:02:03.4`、`1:02:03:04`、`1230ms`、`12300t`。
    fn read(self, s: &str) -> Option<f64> {
        let s = s.trim();
        let number = |s: &str| {
            let plain = |b: u8| b.is_ascii_digit() || b == b'.';
            (!s.is_empty() && s.bytes().all(plain))
                .then(|| s.parse::<f64>().ok())
                .flatten()
        };
        let p: Vec<&str> = s.split(':').collect();
        let t = match p[..] {
            [one] => {
                let cut = one.find(|c: char| c.is_ascii_alphabetic());
                let (n, unit) = one.split_at(cut.unwrap_or(one.len()));
                number(n)?
                    * match unit {
                        "" | "s" => 1.0,
                        "ms" => 1e-3,
                        "m" => 60.0,
                        "h" => 3600.0,
                        "f" => 1.0 / self.frames,
                        "t" => 1.0 / self.ticks,
                        _ => return None,
                    }
            }
            [m, s] => number(m)? * 60.0 + number(s)?,
            [h, m, s] => number(h)? * 3600.0 + number(m)? * 60.0 + number(s)?,
            [h, m, s, f] => {
                number(h)? * 3600.0 + number(m)? * 60.0 + number(s)? + number(f)? / self.frames
            }
            _ => return None,
        };
        t.is_finite().then_some(t)
    }

    /// 从什么时候到什么时候。
    fn span(self, n: Xml) -> (Option<f64>, Option<f64>) {
        let read = |name| attr(n, name).and_then(|v| self.read(v));
        let at = read("begin");
        let end = read("end").or_else(|| Some(at? + read("dur")?));
        (at, end.filter(|e| at.is_none_or(|a| *e >= a)))
    }
}

/// 一行里的各种东西。
#[derive(Default)]
struct Said {
    parts: Vec<Part>,
    more: Vec<String>,
    sound: String,
}

impl Said {
    /// `time`：外面那一层写的时间。
    fn walk(&mut self, n: Xml, clock: Clock, time: (Option<f64>, Option<f64>)) {
        for c in n.children() {
            if c.is_text() {
                self.parts.push(Part {
                    text: c.text().unwrap_or_default().to_owned(),
                    at: time.0,
                    end: time.1,
                    ..Part::default()
                });
                continue;
            }
            if !c.is_element() {
                continue;
            }
            match (c.tag_name().name(), attr(c, "role"), attr(c, "ruby")) {
                ("br", ..) => self.parts.push(Part::plain(" ")),
                ("metadata", ..) => {}
                (_, Some("x-translation"), _) => {
                    let t = plain(c);
                    if !t.is_empty() {
                        self.more.push(t);
                    }
                }
                (_, Some("x-roman"), _) => {
                    let t = plain(c);
                    if !self.sound.is_empty() && !t.is_empty() {
                        self.sound.push(' ');
                    }
                    self.sound += &t;
                }
                (_, _, Some("container")) => self.ruby(c, clock, time),
                // 没有写在容器里的注音，不能混进正文。
                (_, _, Some("text" | "textContainer" | "delimiter")) => {}
                _ => {
                    let own = clock.span(c);
                    self.walk(c, clock, if own.0.is_some() { own } else { time });
                }
            }
        }
    }

    /// 汉字和上面的假名；时间常常写在假名上。
    fn ruby(&mut self, n: Xml, clock: Clock, time: (Option<f64>, Option<f64>)) {
        let of = |k: &'static str| n.descendants().filter(move |c| attr(*c, "ruby") == Some(k));
        let text = |k| -> String { of(k).map(plain).collect() };
        let own = clock.span(n);
        let base = of("base").map(|b| clock.span(b)).find(|t| t.0.is_some());
        let over: Vec<_> = of("text").map(|t| clock.span(t)).collect();
        let over = (
            over.iter().filter_map(|t| t.0).reduce(f64::min),
            over.iter().filter_map(|t| t.1).reduce(f64::max),
        );
        let all = [Some(own), base, Some(over)].into_iter().flatten();
        let (at, end) = all.into_iter().find(|t| t.0.is_some()).unwrap_or(time);
        self.parts.push(Part {
            text: text("base"),
            at,
            end,
            over: Some(text("text")).filter(|t| !t.is_empty()),
        });
    }
}

/// 一段里的字，空白合成一个空格。
fn plain(n: Xml) -> String {
    let all: String = n
        .descendants()
        .filter(Node::is_text)
        .filter_map(|t| t.text())
        .collect();
    all.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 写在文件开头、按行的编号对应的翻译或者读音。有几种语言时要界面的那种，没有就要第一种。
fn apart<'a>(doc: &'a Document, kind: &str, tongue: &str) -> HashMap<&'a str, String> {
    let all = || doc.descendants().filter(|n| n.tag_name().name() == kind);
    let like = |n: &Xml| {
        let lang = attr(*n, "lang").unwrap_or_default().to_lowercase();
        let (own, script) = (tongue.to_lowercase(), |l: &str| l.contains("hant"));
        let first = |l: &str| l.split('-').next().unwrap_or_default().to_owned();
        // 繁体和简体各有各的。
        let hant = script(&lang) || lang.ends_with("tw") || lang.ends_with("hk");
        first(&lang) == first(&own) && (first(&own) != "zh" || hant == own.ends_with("tw"))
    };
    let Some(one) = all().find(like).or_else(|| all().next()) else {
        return HashMap::new();
    };
    one.children()
        .filter_map(|t| Some((attr(t, "for")?, plain(t))))
        .filter(|(_, t)| !t.is_empty())
        .collect()
}

/// 有的软件写漏了名字空间的声明，在最外面一层补上再读。
fn declared(text: &str) -> Cow<'_, str> {
    let mut text = Cow::Borrowed(text);
    for _ in 0..8 {
        let Err(Error::UnknownNamespace(prefix, _)) = Document::parse(&text) else {
            break;
        };
        let Some(at) = text.find("<tt").map(|i| i + 3) else {
            break;
        };
        let more = format!(" xmlns:{prefix}=\"{prefix}\"");
        text.to_mut().insert_str(at, &more);
    }
    text
}

/// `tongue`：界面的语言。不是好的 XML 时是空的。
pub(super) fn read(text: &str, tongue: &str) -> Vec<Draft> {
    if specular_subs::ttml::is_too_deep(text) {
        return Vec::new();
    }
    let text = declared(text.trim_end());
    let Ok(doc) = Document::parse(&text) else {
        return Vec::new();
    };
    let clock = Clock::of(doc.root_element());
    let more = apart(&doc, "translation", tongue);
    let sound = apart(&doc, "transliteration", "");
    let lines = doc.descendants().filter(|n| n.tag_name().name() == "p");
    let mut out: Vec<Draft> = lines
        .filter_map(|p| {
            let (at, end) = clock.span(p);
            let mut said = Said::default();
            said.walk(p, clock, (None, None));
            let key = attr(p, "key").unwrap_or_default();
            if said.more.is_empty() {
                said.more.extend(more.get(key).cloned());
            }
            if said.sound.is_empty() {
                said.sound = sound.get(key).cloned().unwrap_or_default();
            }
            Some(Draft {
                at: Some(at?),
                end,
                parts: said.parts,
                more: said.more,
                sound: said.sound,
                singer: attr(p, "agent").unwrap_or_default().trim().to_owned(),
            })
        })
        .collect();
    out.sort_by(|a, b| a.start().total_cmp(&b.start()));
    out
}
