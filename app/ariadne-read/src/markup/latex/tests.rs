use specular_textdoc::markdown::{Formulas, Writer};
use specular_textdoc::tex::Tex;

use super::super::Desk;
use super::{bib, units, write};

const PAPER: &str = r#"\documentclass[11pt]{article}
\usepackage{amsmath,siunitx} % 宏包
\newcommand{\R}{\mathbb{R}}
\newcommand{\pair}[2][x]{\langle #1, #2 \rangle}
\newcommand{\ours}{\textsc{Ariadne}\xspace}
\newcommand{\be}{\begin{equation}}
\newcommand{\ee}{\end{equation}}
\newtheorem{thm}{Theorem}[section]
\newtheorem{lem}[thm]{Lemma}
\newif\ifdraft \draftfalse
\title{On Threads\thanks{Supported by nobody.}}
\author{A. Weaver \and B. Spinner}
\date{2024}
\begin{document}
\maketitle
\begin{abstract}
We study \ours and its uses.
\end{abstract}
\section{Introduction}\label{sec:intro}
Caf\'e, na\"{\i}ve, Erd\H{o}s, \c{c}a --- ``quoted'' 5\,000~km, 50\% off.
See \ref{eq:e}, Figure~\ref{fig:a} and \cite[p.~3]{knuth,lamport}. % 注释 $
\ifdraft DRAFT \else FINAL \fi
A value of \SI{9.8}{\metre\per\second\squared} and \num{1.5e-3}.
\be \label{eq:e} E = mc^2 \ee
\begin{align}
a &= b \label{eq:a} \\
c &= d \nonumber
\end{align}
Inline $x \in \R$ and \(\pair{y}\).
\subsection*{Lists}
\begin{enumerate}
  \item First
  \item Second
  \begin{itemize}
    \item inner \textbf{bold {\itshape both}} \item[$\star$] starred
  \end{itemize}
\end{enumerate}
\begin{thm}[Euclid]\label{thm:e} There are many primes. \end{thm}
\begin{lem} Also. \end{lem}
\begin{proof} Trivial. \end{proof}
\begin{figure}[ht]
  \centering
  \includegraphics[width=0.5\textwidth]{plot}
  \caption{A plot}\label{fig:a}
\end{figure}
\begin{table}
\caption{Numbers}
\begin{tabular}{l|*{2}{r}@{}}
\toprule
Name & \multicolumn{2}{c}{Values} \\
\midrule
\multirow{2}{*}{a} & 1 & 2 \\
 & 3 & 4 \\ \cmidrule(lr){1-2}
b \& c & 5 & 6 \\[2pt]
\bottomrule
\end{tabular}
\end{table}
\verb|\raw{%}| and \unknown{kept} text\footnote{A \emph{note}.}
\begin{verbatim}
\section{not} % 照原样
\end{verbatim}
\input{part}
\appendix
\section{More}
\begin{thebibliography}{9}
\bibitem{lamport} L. Lamport. \emph{LaTeX}.
\bibitem{knuth} D. Knuth. \emph{The TeXbook}, 1984.
\end{thebibliography}
\end{document}
rest"#;

fn made(text: &str) -> (String, usize, usize, usize) {
    let mut tex = Tex::default();
    let none = |_: &str| None;
    let near = |rel: &str| {
        Some(match rel {
            "part.tex" => "Included part, see Section~\\ref{sec:intro}.\n".to_owned(),
            "refs.bib" => BIB.to_owned(),
            _ => return None,
        })
    };
    let mut desk = Desk {
        w: Writer::new(&none, Formulas::Source, &mut tex),
        near: &near,
        there: &|rel| matches!(rel, "part.tex" | "refs.bib" | "plot.pdf"),
        raw: 0,
        lost: 0,
        odd: 0,
    };
    let html = write(text, &mut desk);
    (html, desk.raw, desk.lost, desk.odd)
}

fn has(html: &str, all: &[&str]) {
    for w in all {
        assert!(html.contains(w), "缺 {w}\n{html}");
    }
}

#[test]
fn a_paper() {
    let (html, raw, lost, odd) = made(PAPER);
    super::super::tests::sound(&html);
    has(
        &html,
        &[
            "<h1 align=\"center\">On Threads",
            "A. Weaver\u{2003}B. Spinner",
            "<strong>Abstract</strong>",
            "Ariadne</span> and its uses",
            "<h2>1\u{2002}Introduction",
            "Café, naïve, Erdős, ça — “quoted” 5\u{2009}000\u{a0}km, 50% off.",
            "FINAL",
            "9.8\u{a0}m/s²",
            "1.5 × 10⁻³",
            "E = mc^2 \\tag{1}",
            "a &amp;= b \\tag{2}",
            "c &amp;= d \\nonumber",
            "x \\in \\mathbb{R}",
            "\\langle x, y \\rangle",
            "<h3>Lists</h3>",
            "<strong>Theorem\u{a0}1.1</strong> (Euclid)",
            "<strong>Lemma\u{a0}1.2</strong>",
            "<em>Proof.</em>",
            "<strong>Figure\u{a0}1</strong>\u{2002}A plot",
            "<strong>Table\u{a0}1</strong>\u{2002}Numbers",
            "<th align=\"center\" colspan=\"2\">Values</th>",
            "<td rowspan=\"2\">a</td>",
            "<tr><td align=\"right\">3</td><td align=\"right\">4</td></tr>",
            "b &amp; c",
            "<code>\\raw{%}</code>",
            "kept",
            "\\section{not} % 照原样",
            "Included part, see Section\u{a0}<a class=\"link\" href=\"#u-sec:intro\">1</a>",
            "<h2>A\u{2002}More</h2>",
            ">2</a>, <a class=\"link\" href",
            ">1</a>, p.\u{a0}3]",
            "[2] D. Knuth.",
        ],
    );
    assert!(!html.contains("DRAFT"), "{html}");
    assert!(!html.contains("rest"), "{html}");
    assert_eq!((raw, lost, odd), (0, 0, 1), "{html}");
}

const BIB: &str = r#"@string{cacm = "Commun. {ACM}"}
@article{dijkstra68, author = {Edsger W. Dijkstra}, title = "Go To {Statement} Considered Harmful",
  journal = cacm # {!}, volume = 11, number = 3, pages = {147--148}, year = 1968, doi = {10.1145/362929.362947}}
@Book{gof, title={Design Patterns}, author={Gamma, Erich and Helm, Richard and others}, year={1994},
  publisher={Addison--Wesley}}
@comment{nothing}
@misc{unused, title={Unused}, author={{The Team}}}
"#;

#[test]
fn a_library() {
    let all = bib::read(BIB);
    assert_eq!(all.len(), 3);
    assert_eq!(all[0].get("journal"), Some("Commun. {ACM}!"));
    assert_eq!(all[0].people(), [("Dijkstra".into(), "Edsger W.".into())]);
    assert_eq!(all[1].people().len(), 3);
    assert_eq!(all[2].people(), [("The Team".into(), String::new())]);
    assert_eq!(bib::plain("Erd{\\H o}s \\& {\\ss} --"), "Erdős & ß –");
    let (html, _, lost, odd) = made(
        "\\documentclass{article}\\begin{document}\\citet{gof}, \\cite{dijkstra68}, \\cite{gone}\n\n\
         \\bibliographystyle{plain}\\bibliography{refs}\\end{document}",
    );
    has(
        &html,
        &[
            "Gamma et al. [1]</a>",
            ">2</a>]",
            ">gone</a>]",
            "Edsger W. Dijkstra. Go To Statement Considered Harmful. <em>Commun. ACM!</em> 11(3): 147–148. 1968.",
            "Erich Gamma, Richard Helm et al.",
            "https://doi.org/10.1145/362929.362947",
        ],
    );
    assert!(!html.contains("Unused"), "{html}");
    assert_eq!((lost, odd), (0, 0));
}

#[test]
fn slides_and_steps() {
    let (html, ..) = made(
        "\\documentclass{beamer}\\begin{document}\\begin{frame}[t]{Plan}\\begin{itemize}\
         \\item<1-> One \\pause \\item<2-> \\alert<2>{Two}\\end{itemize}\\end{frame}\
         \\begin{algorithm}\\caption{Sum}\\begin{algorithmic}[1]\\Require $n$\\State $s \\gets 0$\
         \\For{$i$ in $1..n$}\\State add \\Comment{go}\\EndFor\\State \\Return $s$\
         \\end{algorithmic}\\end{algorithm}\\end{document}",
    );
    super::super::tests::sound(&html);
    has(
        &html,
        &[
            "<h3>Plan</h3>",
            "<li>One",
            "color:#cc0000\">Two",
            "Algorithm\u{a0}1</strong>\u{2002}Sum",
            "<strong>Require:</strong>",
            "<strong>end for</strong>",
        ],
    );
}

/// 写坏了的、套得没完的，都要停得下来。
#[test]
fn broken_ones_end() {
    let deep = "{".repeat(50_000);
    let envs = "\\begin{quote}".repeat(3000);
    for text in [
        "\\begin{document} $a \\begin{align} \\item \\frac{",
        "\\newcommand{\\a}{\\a\\a}\\begin{document}\\a",
        "\\def\\b#1{#1#1#1\\b{#1#1}}\\begin{document}\\b{x}",
        "\\begin{document}\\input{part}\\verb|x \\\\[ \\'",
        "\\begin{document}\\iftrue a \\else",
        &format!("\\begin{{document}}{deep}"),
        &format!("\\begin{{document}}{envs}"),
    ] {
        let (html, ..) = made(text);
        super::super::tests::sound(&html);
    }
}

#[test]
fn quantities() {
    let one = |n: &str, a: &[&str]| units::written(n, a).unwrap();
    assert_eq!(
        one("si", &["\\kilo\\gram\\metre\\per\\second\\squared"]),
        "kg\u{2009}m/s²"
    );
    assert_eq!(
        one("si", &["\\joule\\per\\mole\\per\\kelvin"]),
        "J\u{2009}mol⁻¹\u{2009}K⁻¹"
    );
    assert_eq!(one("SI", &["20", "\\degreeCelsius"]), "20\u{a0}°C");
    assert_eq!(one("ang", &["12;30;"]), "12°30′");
    assert_eq!(one("si", &["m/s^2"]), "m/s²");
}

#[test]
fn chinese_papers_say_so() {
    let of = |packs: &str| {
        made(&format!(
            "\\documentclass{{article}}\n\\usepackage[UTF8]{{{packs}}}\n\\begin{{document}}\
             \\begin{{abstract}}x\\end{{abstract}}\\end{{document}}"
        ))
        .0
    };
    has(&of("amsmath, ctex"), &["<strong>摘要</strong>"]);
    has(&of("ctex"), &["<strong>摘要</strong>"]);
    has(&of("amsmath,booktabs"), &["<strong>Abstract</strong>"]);
}
