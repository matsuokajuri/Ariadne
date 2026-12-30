//! 一个个命令。

use std::fmt::Write;

use specular_textdoc::markdown::anchor;

use super::expand::{brackets, must, skip, verb};
use super::{Block, Book, Claim, Cursor, Latex, apart, bib, key, keys, signs, with_lead};
use crate::office::xml::escape;

/// 只管版面的命令，后面跟着几个参数；读起来用不上。
fn quiet(name: &str) -> Option<usize> {
    Some(match name {
        "noindent"
        | "indent"
        | "newpage"
        | "clearpage"
        | "cleardoublepage"
        | "pagebreak"
        | "nopagebreak"
        | "linebreak"
        | "nolinebreak"
        | "smallskip"
        | "medskip"
        | "bigskip"
        | "hfill"
        | "vfill"
        | "hfil"
        | "vfil"
        | "hss"
        | "vss"
        | "tiny"
        | "scriptsize"
        | "footnotesize"
        | "small"
        | "normalsize"
        | "large"
        | "Large"
        | "LARGE"
        | "huge"
        | "Huge"
        | "rmfamily"
        | "sffamily"
        | "upshape"
        | "mdseries"
        | "frontmatter"
        | "mainmatter"
        | "backmatter"
        | "tableofcontents"
        | "listoffigures"
        | "listoftables"
        | "protect"
        | "relax"
        | "leavevmode"
        | "null"
        | "strut"
        | "singlespacing"
        | "doublespacing"
        | "onehalfspacing"
        | "sloppy"
        | "fussy"
        | "twocolumn"
        | "onecolumn"
        | "columnbreak"
        | "printindex"
        | "makeindex"
        | "makeglossaries"
        | "printglossary"
        | "printglossaries"
        | "pause"
        | "raggedbottom"
        | "flushbottom"
        | "/"
        | "@"
        | "!"
        | "selectfont"
        | "boldmath"
        | "unboldmath"
        | "break"
        | "allowbreak"
        | "goodbreak"
        | "allowdisplaybreaks"
        | "newblock"
        | "bgroup"
        | "egroup"
        | "begingroup"
        | "endgroup"
        | "songti"
        | "heiti"
        | "kaishu"
        | "fangsong"
        | "CJKfamily"
        | "balance"
        | "IEEEpeerreviewmaketitle"
        | "titlepage"
        | "topsep"
        | "ignorespaces"
        | "unskip"
        | "null@"
        | "sharp"
        | "nocorr"
        | "xspace"
        | "smartqed"
        | "qedhere"
        | "hline"
        | "toprule"
        | "midrule"
        | "bottomrule"
        | "normalem"
        | "sectionmark"
        | "makebib"
        | "appendixpage"
        | "noappendicestocpagenum"
        | "columnwidth"
        | "textwidth"
        | "linewidth"
        | "date@"
        | "expandafter"
        | "noexpand"
        | "maketitlesupplementary"
        | "nobreak"
        | "penalty"
        | "endgraf"
        | "smallbreak"
        | "medbreak"
        | "bigbreak"
        | "filbreak"
        | "titlecontents" => 0,
        "vspace"
        | "hspace"
        | "vskip"
        | "hskip"
        | "kern"
        | "pagestyle"
        | "thispagestyle"
        | "pagenumbering"
        | "bibliographystyle"
        | "usepackage"
        | "RequirePackage"
        | "documentclass"
        | "hypersetup"
        | "geometry"
        | "theoremstyle"
        | "captionsetup"
        | "lstset"
        | "setmainfont"
        | "setsansfont"
        | "setmonofont"
        | "setCJKmainfont"
        | "setCJKsansfont"
        | "setCJKmonofont"
        | "usetikzlibrary"
        | "usepgfplotslibrary"
        | "tikzset"
        | "pgfplotsset"
        | "markright"
        | "hyphenation"
        | "linespread"
        | "usetheme"
        | "usecolortheme"
        | "usefonttheme"
        | "useinnertheme"
        | "useoutertheme"
        | "index"
        | "phantom"
        | "hphantom"
        | "vphantom"
        | "includeonly"
        | "sisetup"
        | "setlist"
        | "graphicspath@"
        | "newcounter"
        | "stepcounter"
        | "refstepcounter"
        | "newlength"
        | "pdfbookmark"
        | "ctexset"
        | "setmathfont"
        | "fancyhf"
        | "fancyhead"
        | "fancyfoot"
        | "lhead"
        | "chead"
        | "rhead"
        | "lfoot"
        | "cfoot"
        | "rfoot"
        | "logo"
        | "titlegraphic"
        | "newsavebox"
        | "usebox"
        | "mathversion"
        | "DeclareGraphicsExtensions"
        | "usemintedstyle"
        | "setminted"
        | "counterwithin@"
        | "bibpunct"
        | "setcitestyle"
        | "ExecuteBibliographyOptions"
        | "citestyle"
        | "NeedsTeXFormat"
        | "ProvidesPackage"
        | "ProvidesClass"
        | "vadjust"
        | "enlargethispage"
        | "looseness"
        | "tolerance"
        | "emergencystretch"
        | "titlerunning"
        | "authorrunning"
        | "setstretch"
        | "crefname@"
        | "tcbuselibrary"
        | "tcbset"
        | "allsectionsfont"
        | "IEEEoverridecommandlockouts"
        | "SetAlgoLined"
        | "DontPrintSemicolon"
        | "LinesNumbered"
        | "input@"
        | "openup"
        | "newtoks"
        | "subjclass"
        | "received"
        | "acmDOI"
        | "acmISBN"
        | "acmConference"
        | "acmYear"
        | "copyrightyear"
        | "setcopyright"
        | "acmPrice"
        | "PACS"
        | "orcidID"
        | "cortext"
        | "corref"
        | "tnoteref"
        | "ead"
        | "ccsdesc" => 1,
        "setlength" | "addtolength" | "addtocounter" | "markboth" | "fontsize"
        | "newtheoremstyle@" | "settowidth" | "titlespacing" | "titleformat@"
        | "setbeamertemplate@" | "setbeamercolor" | "setbeamerfont" | "SetKwInOut" | "SetKw"
        | "newsubfloat" | "sbox" | "savebox" | "SetKwFunction" | "SetKwComment@"
        | "newfontfamily" | "newCJKfontfamily" | "crefname@@" | "counterwithin" | "patchcmd@"
        | "AtBeginEnvironment" | "fnsymbol@" => 2,
        "addcontentsline" | "crefname" | "Crefname" | "DeclareFontFamily" | "SetKwComment" => 3,
        "titleformat" | "patchcmd" | "titlespacing@" => 5,
        "DeclareFontShape" => 6,
        "newtheoremstyle" => 9,
        "AtBeginDocument" | "AtEndDocument" | "AtBeginSection" | "setbeamertemplate" => 1,
        _ => return None,
    })
}

/// 参数里的字照写，自己不起作用；前面几个参数不要。
fn through(name: &str) -> Option<usize> {
    Some(match name {
        "text"
        | "mbox"
        | "hbox"
        | "textnormal"
        | "textrm"
        | "textsf"
        | "textup"
        | "textmd"
        | "makebox"
        | "framebox"
        | "fbox"
        | "centerline"
        | "leftline"
        | "rightline"
        | "only"
        | "onslide"
        | "uncover"
        | "visible"
        | "alt"
        | "structure"
        | "email"
        | "shortstack"
        | "makecell"
        | "thead"
        | "MakeLowercase"
        | "lowercase"
        | "uppercase"
        | "MakeUppercase"
        | "vbox"
        | "vtop"
        | "llap"
        | "rlap"
        | "smash"
        | "eqparbox@"
        | "frenchspacing"
        | "ruby@"
        | "hologo"
        | "bm@"
        | "textls"
        | "vcenter"
        | "IEEEauthorblockN"
        | "IEEEauthorblockA"
        | "adjincludegraphics@"
        | "acknowledgments"
        | "uppercase@" => 0,
        "raisebox" | "parbox" | "scalebox" | "rotatebox" | "adjustbox" | "foreignlanguage"
        | "hyperlink" | "colorbox@" | "resizebox@" | "IEEEauthorrefmark@" | "bookmark@"
        | "CJKunderline@" | "fontspec" => 1,
        "resizebox" => 2,
        _ => return None,
    })
}

/// 标题的级别。
fn level(name: &str) -> Option<usize> {
    Some(match name {
        "part" => 1,
        "chapter" | "addchap" => 2,
        "section" | "addsec" => 3,
        "subsection" => 4,
        "subsubsection" => 5,
        "paragraph" | "subparagraph" | "minisec" => 6,
        _ => return None,
    })
}

impl Latex<'_, '_> {
    /// 一段字，字样改了，写完改回来。
    fn styled(&mut self, s: &str, b: &mut Block, set: impl FnOnce(&mut super::Look)) {
        let old = b.look(set);
        self.run(s, b);
        b.flush();
        b.look = old;
    }

    pub(super) fn command(&mut self, name: &str, c: &mut Cursor, b: &mut Block) {
        let letters = name.starts_with(|c: char| c.is_ascii_alphabetic());
        if name == "begin" {
            self.environment(c, b);
            return;
        }
        if name == "end" {
            c.arg();
            return;
        }
        if self.beamer && letters {
            c.step();
        }
        // 重音、变音要在符号前面认：`\'e`、`\c{c}`。
        if let Some(mark) = signs::accent(name) {
            let own = c.arg().trim();
            let own = match own.strip_prefix('\\') {
                Some(w) => signs::sign(w).unwrap_or(w).to_owned(),
                None => own.trim_matches(['{', '}']).to_owned(),
            };
            b.run.push_str(&escape(&signs::accented(&own, mark)));
            return;
        }
        if let Some(w) = signs::sign(name) {
            b.run.push_str(w);
            if letters {
                // 名字后面的空白不算，写成 `\LaTeX{}` 的留着。
                c.at += skip(c.rest());
                if c.rest().starts_with("{}") {
                    c.at += 2;
                }
            }
            return;
        }
        if let Some(l) = level(name) {
            let star = c.star();
            c.opt();
            let title = c.arg();
            self.heading(l, star, title, b);
            return;
        }
        match name {
            "\\" | "newline" | "tabularnewline" => {
                c.star();
                if let Some((g, n)) = brackets(c.rest())
                    && g.starts_with(|c: char| c.is_ascii_digit() || "-.\\".contains(c))
                {
                    c.at += n;
                }
                b.html("<br/>");
            }
            "par" => b.par(),
            "(" => {
                let r = c.rest();
                let end = r.find("\\)").unwrap_or(r.len());
                c.at += (end + 2).min(r.len());
                self.formula(&r[..end], b);
            }
            "[" => {
                let r = c.rest();
                let end = r.find("\\]").unwrap_or(r.len());
                c.at += (end + 2).min(r.len());
                self.display("displaymath", &r[..end], b);
            }
            "ensuremath" => {
                let t = c.arg();
                self.formula(t, b);
            }
            "ce" | "cf@" | "chemfig" | "cee" => {
                let t = c.arg();
                self.formula(&format!("\\ce{{{t}}}"), b);
            }
            "emph" | "textit" | "textsl" => {
                let t = c.arg();
                self.styled(t, b, |l| l.slant = !l.slant);
            }
            "textbf" => {
                let t = c.arg();
                self.styled(t, b, |l| l.bold = true);
            }
            "texttt" => {
                let t = c.arg();
                self.styled(t, b, |l| l.mono = true);
            }
            "textsc" => {
                let t = c.arg();
                self.styled(t, b, |l| l.small = true);
            }
            "underline" | "uline" | "uwave" | "ul" | "uuline" | "CJKunderline" => {
                let t = c.arg();
                self.styled(t, b, |l| l.under = true);
            }
            "sout" | "st" | "xout" => {
                let t = c.arg();
                self.styled(t, b, |l| l.strike = true);
            }
            "alert" => {
                let t = c.arg();
                self.styled(t, b, |l| l.color = "#cc0000".into());
            }
            "em" | "itshape" | "it" | "slshape" | "sl" => {
                b.look(|l| l.slant = true);
            }
            "bfseries" | "bf" => {
                b.look(|l| l.bold = true);
            }
            "ttfamily" | "tt" => {
                b.look(|l| l.mono = true);
            }
            "scshape" | "sc" => {
                b.look(|l| l.small = true);
            }
            "normalfont" | "rm" | "sf" => {
                b.look(|l| *l = super::Look::default());
            }
            "color" => {
                let model = c.opt();
                let spec = c.arg();
                let ink = self.tint(model, spec);
                b.look(|l| l.color = ink);
            }
            "textcolor" => {
                let model = c.opt();
                let spec = c.arg();
                let ink = self.tint(model, spec);
                let t = c.arg();
                self.styled(t, b, |l| l.color = ink);
            }
            "colorbox" | "fcolorbox" | "hl" => {
                let model = c.opt();
                if name == "fcolorbox" {
                    c.arg();
                }
                let ink = match name {
                    "hl" => "#fff200".to_owned(),
                    _ => self.tint(model, c.arg()),
                };
                let t = self.inline(c.arg());
                b.html(&format!(
                    "<span style=\"background-color:{}\">{t}</span>",
                    if ink.is_empty() { "transparent" } else { &ink }
                ));
            }
            "definecolor" => {
                let name = c.arg();
                let model = c.arg();
                if let Some(v) = self.color(Some(model), c.arg()) {
                    self.colors.insert(name.to_owned(), v);
                }
            }
            "colorlet" => {
                let name = c.arg();
                if let Some(v) = self.color(None, c.arg()) {
                    self.colors.insert(name.to_owned(), v);
                }
            }
            "textsuperscript" | "textsubscript" => {
                let t = self.inline(c.arg());
                let tag = if name.contains("super") { "sup" } else { "sub" };
                b.html(&format!("<{tag}>{t}</{tag}>"));
            }
            "centering" => {
                b.par();
                b.align = " align=\"center\"";
            }
            "raggedleft" => {
                b.par();
                b.align = " align=\"right\"";
            }
            "raggedright" => {
                b.par();
                b.align = "";
            }
            "verb" | "lstinline" | "mintinline" | "path" => {
                if name != "verb" && name != "path" {
                    c.opt();
                }
                if name == "mintinline" {
                    c.arg();
                }
                if name == "path" {
                    c.at += skip(c.rest());
                }
                if let Some((t, n)) = verb(c.rest()) {
                    c.at += n;
                    b.html(&format!("<code>{}</code>", escape(t)));
                }
            }
            "url" | "nolinkurl" => {
                c.at += skip(c.rest());
                if let Some((t, n)) = verb(c.rest()) {
                    c.at += n;
                    b.flush();
                    self.desk.link(t, &escape(t), &mut b.para);
                }
            }
            "href" => {
                c.at += skip(c.rest());
                let (url, n) = verb(c.rest()).unwrap_or(("", 0));
                c.at += n;
                let words = self.inline(c.arg());
                b.flush();
                self.desk.link(
                    &url.replace("\\%", "%").replace("\\#", "#"),
                    &words,
                    &mut b.para,
                );
            }
            "hyperref" => {
                let to = c.opt();
                let words = self.inline(c.arg());
                b.flush();
                match to {
                    Some(t) => self.desk.link(&format!("#{t}"), &words, &mut b.para),
                    None => b.para.push_str(&words),
                }
            }
            "texorpdfstring" => {
                let t = c.arg();
                c.arg();
                self.run(t, b);
            }
            "hypertarget" => {
                let to = c.arg();
                b.html(&anchor(to));
            }
            "label" => {
                let t = c.arg().trim().to_owned();
                b.html(&anchor(&t));
                self.labels.insert(t, self.mark.clone());
            }
            "ref" | "pageref" | "autoref" | "cref" | "Cref" | "vref" | "nameref" | "eqref"
            | "subref" | "autoref*" | "fref" | "prettyref" | "labelcref" => {
                c.star();
                let t = c.arg();
                for (i, one) in t.split(',').enumerate() {
                    if i > 0 {
                        b.run.push_str(", ");
                    }
                    self.later(if name == "eqref" { 'e' } else { 'r' }, one, b);
                }
            }
            "footnote" | "thanks" | "endnote" | "tablefootnote" | "sidenote" | "footnotetext" => {
                c.opt();
                let t = c.arg();
                let open = self.notes.iter().position(Option::is_none);
                match open.filter(|_| name == "footnotetext") {
                    Some(i) => {
                        let made = self.blocks(t);
                        self.notes[i] = Some(made);
                    }
                    None => self.note(Some(t), b),
                }
            }
            "footnotemark" => {
                c.opt();
                self.note(None, b);
            }
            "marginpar" | "marginnote" | "todo" | "note" => {
                c.opt();
                let t = c.arg();
                // 讲稿里的备注、待办，和正文分开。
                let inner = self.blocks(t);
                b.block(&format!("<blockquote>{inner}</blockquote>\n"));
            }
            "includegraphics" | "includesvg" | "includepdf" | "adjincludegraphics" => {
                c.star();
                let opt = c.opt().unwrap_or("");
                c.opt();
                let t = c.arg();
                self.picture(opt, t, b);
            }
            "graphicspath" => {
                let t = c.arg();
                let mut at = 0;
                while let Some((home, n)) = must(&t[at..]) {
                    let home = home.trim_start_matches("./").trim_end_matches('/');
                    if !home.is_empty() {
                        self.pictures.push(format!("{home}/"));
                    }
                    at += n;
                }
            }
            "caption" | "captionof" | "subcaption" => {
                let star = c.star();
                let kind = (name == "captionof").then(|| c.arg().to_owned());
                let sub = (name == "subcaption").then(|| "sub".to_owned());
                c.opt();
                let t = c.arg();
                self.caption(kind.or(sub).as_deref(), star, t, b);
            }
            "subfloat" | "subfigure" | "subcaptionbox" => {
                // 说明在方括号里，图在后面。
                let words = match name {
                    "subcaptionbox" => Some(c.arg()),
                    _ => c.opt(),
                };
                if name == "subcaptionbox" {
                    c.opt();
                }
                let t = c.arg();
                self.run(t, b);
                b.par();
                if let Some(w) = words {
                    self.caption(Some("sub"), false, w, b);
                }
            }
            "title" | "subtitle" | "author" | "date" | "institute" | "affil" | "affiliation"
            | "address" | "institution" | "publishers" => {
                c.opt();
                let t = c.arg();
                let kind = match name {
                    "title" => "title",
                    "subtitle" => "subtitle",
                    _ => "line",
                };
                if t.trim() != "\\today" && !t.trim().is_empty() {
                    self.front.push((kind, t.to_owned()));
                }
            }
            "maketitle" | "titlepage@" => {
                // 标题写在作者前面，不管原来谁先谁后。
                self.front.sort_by_key(|f| match f.0 {
                    "title" => 0,
                    "subtitle" => 1,
                    _ => 2,
                });
                self.cover(b);
            }
            "abstract" => {
                let t = c.arg();
                if !self.quiet {
                    self.summary(t, b);
                }
            }
            "keywords" => {
                let k = self.inline(c.arg());
                b.block(&format!("<p><strong>Keywords</strong>\u{2002}{k}</p>\n"));
            }
            "frametitle" | "framesubtitle" => {
                c.opt();
                let t = self.inline(c.arg());
                let h = if name == "frametitle" { 3 } else { 4 };
                b.block(&format!("<h{h}>{t}</h{h}>\n"));
            }
            "column" => {
                c.opt();
                c.arg();
                b.par();
            }
            "item" => {
                // 列表外面的。
                let label = c.opt().map(|l| self.inline(l));
                b.par();
                b.html(&with_mark(label.as_deref()));
            }
            "appendix" => self.appendix(),
            "today" => {}
            "and" => b.run.push_str(", "),
            "rule" => {
                c.opt();
                let wide = c.arg();
                c.arg();
                if super::share(wide).is_some_and(|w| w > 30.0) {
                    b.block("<hr/>\n");
                }
            }
            "hrule" | "hrulefill" | "horizontalline" => b.block("<hr/>\n"),
            "ding" => b.run.push_str(match c.arg().trim() {
                "51" | "52" => "✓",
                "53" | "55" | "56" => "✗",
                _ => "•",
            }),
            "newtheorem" => {
                let star = c.star();
                let own = c.arg().to_owned();
                let with = c.opt();
                let title = c.arg().to_owned();
                let within = c.opt().is_some();
                let other = with.and_then(|w| self.claims.get(w).cloned());
                let claim = Claim {
                    title,
                    counter: match (star, &other) {
                        (true, _) => None,
                        (_, Some(o)) => o.counter.clone(),
                        _ => Some(own.clone()),
                    },
                    within: within || other.is_some_and(|o| o.within),
                };
                self.claims.insert(own, claim);
            }
            "numberwithin" => {
                c.arg();
                self.per_section |= c.arg().trim() == "section";
            }
            "setcounter" => {
                let what = c.arg();
                let n = c.arg().trim().parse::<i32>().ok();
                let at = match what {
                    "part" => 1,
                    "chapter" => 2,
                    "section" => 3,
                    "subsection" => 4,
                    _ => 0,
                };
                match (what, n) {
                    ("secnumdepth", Some(n)) if !self.beamer => self.numbered = n,
                    (_, Some(n)) if at > 0 => self.counts[at] = n.max(0) as u32,
                    ("figure" | "table" | "equation" | "algorithm", Some(n)) => {
                        self.figures.insert(what.to_owned(), n.max(0) as u32);
                    }
                    _ => {}
                }
            }
            "newacronym" | "DeclareAcronym" => {
                c.opt();
                let own = c.arg().to_owned();
                if name == "DeclareAcronym" {
                    let all = keys(c.arg());
                    let v = |n| key(&all, n).unwrap_or("").to_owned();
                    self.short.insert(own, (v("short"), v("long")));
                } else {
                    let short = c.arg().to_owned();
                    self.short.insert(own, (short, c.arg().to_owned()));
                }
            }
            "newglossaryentry" => {
                let own = c.arg().to_owned();
                let all = keys(c.arg());
                let n = key(&all, "name").unwrap_or(&own).to_owned();
                self.short.insert(own, (n.clone(), n));
            }
            "gls" | "Gls" | "glspl" | "Glspl" | "ac" | "acs" | "acp" | "acl" | "acf" | "Ac"
            | "acrshort" | "acrlong" | "acrfull" | "GLS" => {
                c.star();
                c.opt();
                let own = c.arg();
                let (short, long) = self
                    .short
                    .get(own)
                    .cloned()
                    .unwrap_or_else(|| (own.to_owned(), own.to_owned()));
                let words = match name {
                    "acl" | "acrlong" => long,
                    "acf" | "acrfull" => format!("{long} ({short})"),
                    "glspl" | "Glspl" | "acp" => format!("{short}s"),
                    _ => short,
                };
                self.run(&words, b);
            }
            "bibliography" | "printbibliography" => {
                c.opt();
                if name == "bibliography" {
                    let own = c.arg().to_owned();
                    self.files
                        .extend(own.split(',').map(|f| f.trim().to_owned()));
                }
                if !self.quiet {
                    self.library(b);
                }
            }
            "addbibresource" => {
                c.opt();
                let own = c.arg().trim().to_owned();
                self.files.push(own);
            }
            "setbeamertemplate" => {
                c.arg();
                c.opt();
                if c.rest().starts_with('{') {
                    c.arg();
                }
            }
            _ if name.to_ascii_lowercase().contains("cite") => self.cite(name, c, b),
            _ => self.other(name, c, b),
        }
    }

    fn other(&mut self, name: &str, c: &mut Cursor, b: &mut Block) {
        if let Some(n) = quiet(name) {
            c.star();
            if n > 0 || !c.rest().starts_with(' ') {
                while c.opt().is_some() {}
            }
            // `\vskip 3pt` 这样不写括号的长度。
            if matches!(
                name,
                "vskip" | "hskip" | "kern" | "penalty" | "tolerance" | "looseness"
            ) && !c.rest().trim_start().starts_with('{')
            {
                let r = c.rest();
                let from = skip(r);
                let end = r[from..]
                    .find(|c: char| !(c.is_ascii_alphanumeric() || "-.=\\".contains(c)))
                    .map_or(r.len(), |e| from + e);
                c.at += end;
                return;
            }
            for _ in 0..n {
                if c.rest()[skip(c.rest())..].starts_with(['{', '\\']) {
                    c.arg();
                }
                c.opt();
            }
            if n == 0 && name.starts_with(|c: char| c.is_ascii_alphabetic()) {
                c.at += skip(c.rest());
            }
            return;
        }
        if let Some(n) = through(name) {
            c.star();
            while c.opt().is_some() {}
            for _ in 0..n {
                c.arg();
                c.opt();
            }
            if c.rest()[skip(c.rest())..].starts_with('{') {
                let t = c.arg();
                self.run(t, b);
            }
            return;
        }
        if !self.quiet && name.len() > 1 {
            self.odd.insert(name.to_owned());
        }
    }

    /// 已经排好的文献表：`\bibitem[张三(2010)]{键} …`。
    pub(super) fn bibitems(&mut self, s: &str, b: &mut Block) {
        let title = self.title("references");
        b.block(&format!("<h2>{title}</h2>\n"));
        let all = apart(s, |r| r.starts_with("\\bibitem").then_some(8));
        for one in all.into_iter().skip(1) {
            let mut c = Cursor { s: one, at: 0 };
            let label = c.opt().map(str::to_owned);
            let key = c.arg().trim().to_owned();
            // natbib 的写法：`作者(年份)全部作者`。
            let by = label.as_deref().and_then(|l| {
                let l = l.trim_matches(['{', '}']);
                let (who, rest) = l.split_once('(')?;
                let (year, _) = rest.split_once(')')?;
                Some((self.inline(who), escape(year)))
            });
            self.books.push(Book {
                key: key.clone(),
                by,
            });
            let n = self.books.len();
            let inner = self.blocks(c.rest());
            let lead = format!("{}[{n}] ", anchor(&format!("cite-{key}")));
            b.block(&with_lead(&lead, inner.trim_start()));
        }
    }

    /// 文献库里引用到的那几条。
    fn library(&mut self, b: &mut Block) {
        let mut all = Vec::new();
        let mut found = false;
        for f in std::mem::take(&mut self.files) {
            let name = match f.ends_with(".bib") {
                true => f,
                false => format!("{f}.bib"),
            };
            if let Some(text) = self.desk.piece(&name) {
                found = true;
                all.extend(bib::read(&text));
            }
        }
        if !found {
            return;
        }
        let whole = self.asked.iter().any(|a| a == "*");
        let mut own: Vec<&bib::Entry> = Vec::new();
        for k in &self.asked {
            if let Some(e) = all.iter().find(|e| e.key == *k)
                && !own.iter().any(|o| o.key == e.key)
            {
                own.push(e);
            }
        }
        if whole {
            for e in &all {
                if own.len() < 5000 && !own.iter().any(|o| o.key == e.key) {
                    own.push(e);
                }
            }
        }
        if own.is_empty() {
            return;
        }
        let title = self.title("references");
        b.block(&format!("<h2>{title}</h2>\n"));
        for e in own {
            let people = e.people();
            let year = e.year();
            let who = match &people[..] {
                [] => String::new(),
                [a] => self.inline(&a.0),
                [a, b] if b.0 != "others" => {
                    format!("{} &amp; {}", self.inline(&a.0), self.inline(&b.0))
                }
                [a, ..] => format!("{} et al.", self.inline(&a.0)),
            };
            self.books.push(Book {
                key: e.key.clone(),
                by: (!who.is_empty()).then(|| (who, escape(&year))),
            });
            let words = self.entry(e, &people, &year);
            let _ = writeln!(
                b.out,
                "<p>{}[{}] {words}</p>",
                anchor(&format!("cite-{}", e.key)),
                self.books.len()
            );
        }
    }

    /// 一条文献写成一行。
    fn entry(&mut self, e: &bib::Entry, people: &[(String, String)], year: &str) -> String {
        let mut out = String::new();
        for (i, (last, first)) in people.iter().enumerate() {
            if i > 0 {
                out.push_str(if last == "others" { " " } else { ", " });
            }
            if last == "others" {
                out.push_str("et al.");
                continue;
            }
            let name = self.inline(&format!("{first} {last}"));
            out.push_str(&name);
        }
        let put = |out: &mut String, words: String, slant: bool| {
            if words.is_empty() {
                return;
            }
            if !out.is_empty() {
                out.push_str(if out.ends_with(['.', '?', '!']) {
                    " "
                } else {
                    ". "
                });
            }
            match slant {
                true => {
                    let _ = write!(out, "<em>{words}</em>");
                }
                false => out.push_str(&words),
            }
        };
        let f = |n: &str| e.get(n).unwrap_or("").to_owned();
        let title = self.inline(&f("title"));
        put(&mut out, title, false);
        let home = ["journal", "journaltitle", "booktitle"]
            .iter()
            .find_map(|n| e.get(n))
            .unwrap_or("")
            .to_owned();
        let mut home = self.inline(&home);
        if !home.is_empty() {
            home = format!("<em>{home}</em>");
        }
        let (volume, number, pages) = (f("volume"), f("number"), f("pages"));
        if !volume.is_empty() {
            let _ = write!(home, " {}", self.inline(&volume));
        }
        if !number.is_empty() && !home.is_empty() {
            let _ = write!(home, "({})", self.inline(&number));
        }
        if !pages.is_empty() {
            let _ = write!(home, ": {}", self.inline(&pages));
        }
        put(&mut out, home, false);
        for n in ["publisher", "school", "institution", "howpublished", "note"] {
            let v = self.inline(&f(n));
            put(&mut out, v, false);
        }
        put(&mut out, escape(year), false);
        let link = match (e.get("doi"), e.get("url")) {
            (Some(d), _) => {
                let d = d.trim_start_matches("https://doi.org/");
                format!("https://doi.org/{d}")
            }
            (_, Some(u)) => u
                .trim_start_matches("\\url{")
                .trim_end_matches('}')
                .to_owned(),
            _ => String::new(),
        };
        if !link.is_empty() {
            put(&mut out, "\u{200b}".into(), false);
            self.desk.link(&link, &escape(&link), &mut out);
        }
        out
    }
}

fn with_mark(label: Option<&str>) -> String {
    format!("{} ", label.unwrap_or("•"))
}
