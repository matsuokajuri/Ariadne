//! The little pictures of note tags. The numbers are those of [MS-ONE] 2.3.86 as listed in
//! onenote_parser 2.1.1 (`note_tag_shape.rs`, MPL-2.0,
//! <https://github.com/msiemens/onenote.rs>); the drawings are our own.

use std::fmt::Write;

use crate::html::{clip, escape};

const BLUE: &str = "#3b78c9";
const GREEN: &str = "#4c9a4c";
const YELLOW: &str = "#e0a100";
const RED: &str = "#d13438";
const ORANGE: &str = "#e8751a";
const PINK: &str = "#e06aa8";
const GREY: &str = "#7a7a7a";

#[derive(Clone, Copy, PartialEq)]
enum Figure {
    Nothing,
    /// A check box with something drawn in it.
    Box(&'static str),
    Path(&'static str),
    Flag,
    Circle(&'static str),
    Target {
        solid: bool,
    },
    Square,
    /// A character stands for the rarer ones.
    Sign(char),
}

const STAR: &str = "M8 1.2l2.1 4.5 4.9.6-3.6 3.4 1 4.9L8 12.2l-4.4 2.4 1-4.9L1 6.3l4.9-.6z";
const BURST: &str = "M8 1l1.4 3.6L13 3l-1.6 3.6L15 8l-3.6 1.4L13 13l-3.6-1.6L8 15l-1.4-3.6L3 13l1.6-3.6L1 8l3.6-1.4L3 3l3.6 1.6z";
const RIGHT: &str = "M1.5 6h7V2.5L15 8l-6.5 5.5V10h-7z";
const LEFT: &str = "M14.5 6h-7V2.5L1 8l6.5 5.5V10h7z";
const DOWN: &str = "M6 1.5v7H2.5L8 15l5.5-6.5H10v-7z";
const UP: &str = "M6 14.5v-7H2.5L8 1l5.5 6.5H10v7z";
const TRIANGLE: &str = "M8 2l6.5 12h-13z";
const CHECK: &str = "M1.5 8.5l2-2L7 10l6-7.5 1.8 1.6L7.2 14z";
const CROSS: &str = "M3 1.5L8 6l5-4.5L14.5 3 10 8l4.5 5-1.5 1.5L8 10l-5 4.5L1.5 13 6 8 1.5 3z";
const BANG: &str = "M6.5 1.5h3l-.5 8H7zM6.5 11.5h3v3h-3z";

/// The figures blue, green and yellow share, in the order of their numbers.
const SERIES: [Figure; 21] = [
    Figure::Box("1"),
    Figure::Circle("1"),
    Figure::Box("2"),
    Figure::Circle("2"),
    Figure::Box("3"),
    Figure::Circle("3"),
    Figure::Path(BURST),
    Figure::Path(CHECK),
    Figure::Circle(""),
    Figure::Path(DOWN),
    Figure::Path(LEFT),
    Figure::Path(RIGHT),
    Figure::Target { solid: true },
    Figure::Path(STAR),
    Figure::Sign('\u{2600}'),
    Figure::Target { solid: false },
    Figure::Path(TRIANGLE),
    Figure::Sign('\u{2602}'),
    Figure::Path(UP),
    Figure::Sign('\u{203B}'),
    Figure::Path(CROSS),
];

/// Numbers 106 to 143, and 18 to 27 before them.
const SIGNS: [char; 48] = [
    '\u{1F4C7}',
    '\u{1F465}',
    '\u{23F0}',
    '\u{1F4A1}',
    '\u{1F4CC}',
    '\u{1F3E0}',
    '\u{1F4AC}',
    '\u{1F642}',
    '\u{1F397}',
    '\u{1F511}',
    '\u{1F4E7}',
    '\u{2709}',
    '\u{1F4E8}',
    '\u{1F4F1}',
    '\u{1F4DE}',
    '\u{2753}',
    '\u{1F4CE}',
    '\u{2639}',
    '\u{1F464}',
    '\u{1F468}',
    '\u{1F465}',
    '\u{1F514}',
    '\u{1F4C7}',
    '\u{1F339}',
    '\u{1F4C5}',
    '\u{266A}',
    '\u{1F39E}',
    '\u{275D}',
    '\u{1F30D}',
    '\u{1F517}',
    '\u{1F4BB}',
    '\u{2708}',
    '\u{1F697}',
    '\u{1F50D}',
    '\u{1F4CA}',
    '\u{1F512}',
    '\u{1F4D6}',
    '\u{1F4D4}',
    '\u{1F4C4}',
    '\u{1F52C}',
    '\u{1F58A}',
    '\u{1F4B2}',
    '\u{1F4B0}',
    '\u{1F5D3}',
    '\u{26A1}',
    '\u{2601}',
    '\u{2764}',
    '\u{1F33B}',
];

fn figure(shape: u32) -> (Figure, &'static str) {
    let series = |i: u32| SERIES.get(i as usize).copied().unwrap_or(Figure::Nothing);
    let sign = |i: u32| {
        let c = SIGNS.get(i as usize);
        c.map_or(Figure::Square, |c| Figure::Sign(*c))
    };
    match shape {
        0 => (Figure::Nothing, GREY),
        1..=12 => {
            let marks = ["", STAR, BANG, RIGHT];
            let mark = marks.get((shape as usize - 1) / 3).copied().unwrap_or("");
            let colour = match shape % 3 {
                1 => GREEN,
                2 => YELLOW,
                _ => BLUE,
            };
            (Figure::Box(mark), colour)
        }
        13 => (Figure::Path(STAR), YELLOW),
        14 => (Figure::Flag, BLUE),
        15 => (Figure::Sign('?'), "#7b4fb5"),
        16 => (Figure::Path(RIGHT), BLUE),
        17 => (Figure::Path(BANG), RED),
        18..=27 => (sign(shape - 18), GREY),
        // Blue has no arrow to the right among these, yellow no star.
        28..=38 => (series(shape - 28), BLUE),
        39..=47 => (series(shape - 27), BLUE),
        48..=68 => (series(shape - 48), GREEN),
        69..=81 => (series(shape - 69), YELLOW),
        82..=88 => (series(shape - 68), YELLOW),
        89 => (Figure::Flag, RED),
        90 => (Figure::Flag, "#dc5a5d"),
        91 => (Figure::Flag, "#e68183"),
        92 => (Figure::Flag, "#efa8a9"),
        93 => (Figure::Flag, RED),
        94 => (Figure::Box("\u{1F464}"), BLUE),
        95 => (Figure::Box("\u{1F464}"), YELLOW),
        96 => (Figure::Box("\u{1F464}"), GREEN),
        97 => (Figure::Box("\u{2691}"), BLUE),
        98 => (Figure::Box("\u{2691}"), RED),
        99 => (Figure::Box("\u{2691}"), GREEN),
        100 => (Figure::Square, RED),
        101 => (Figure::Square, YELLOW),
        102 => (Figure::Square, BLUE),
        103 => (Figure::Square, GREEN),
        104 => (Figure::Square, ORANGE),
        105 => (Figure::Square, PINK),
        106..=143 => (sign(shape - 96), GREY),
        _ => (Figure::Square, GREY),
    }
}

/// Draws a tag; `done` ticks it off if it is of a kind that can be. Nothing for tags that only colour the text.
pub fn icon(out: &mut String, shape: u32, done: bool, label: &str) {
    let (figure, colour) = figure(shape);
    if figure == Figure::Nothing {
        return;
    }
    out.push_str("<svg class=\"on-g\" viewBox=\"0 0 16 16\">");
    let label = clip(label.trim(), 200);
    if !label.is_empty() {
        out.push_str("<title>");
        escape(out, label);
        out.push_str("</title>");
    }
    let letter = |out: &mut String, s: &str, size: u32, y: f64| {
        let _ = write!(
            out,
            "<text x=\"8\" y=\"{y}\" font-size=\"{size}\" font-weight=\"bold\" \
             text-anchor=\"middle\" fill=\"{colour}\">{s}</text>"
        );
    };
    let _ = match figure {
        Figure::Nothing => Ok(()),
        Figure::Box(mark) => {
            let _ = write!(
                out,
                "<rect x=\"1.5\" y=\"1.5\" width=\"13\" height=\"13\" rx=\"1.5\" \
                 fill=\"#fff\" stroke=\"{colour}\" stroke-width=\"1.5\"/>"
            );
            if mark.starts_with('M') {
                write!(
                    out,
                    "<path transform=\"translate(4 4)scale(.5)\" d=\"{mark}\" fill=\"{colour}\"/>"
                )
            } else {
                letter(out, mark, 9, 11.2);
                Ok(())
            }
        }
        Figure::Path(d) => write!(out, "<path d=\"{d}\" fill=\"{colour}\"/>"),
        // A tick takes the flag's place.
        Figure::Flag if done => Ok(()),
        Figure::Flag => write!(
            out,
            "<path d=\"M3 1h1.5v14H3z\" fill=\"#666\"/>\
             <path d=\"M4.5 2H14l-3 3.2L14 8.5H4.5z\" fill=\"{colour}\"/>"
        ),
        Figure::Circle(digit) => {
            let _ = write!(
                out,
                "<circle cx=\"8\" cy=\"8\" r=\"6.5\" fill=\"#fff\" stroke=\"{colour}\" \
                 stroke-width=\"1.5\"/>"
            );
            letter(out, digit, 9, 11.2);
            Ok(())
        }
        Figure::Target { solid } => write!(
            out,
            "<circle cx=\"8\" cy=\"8\" r=\"6.5\" fill=\"{}\" stroke=\"{colour}\" \
             stroke-width=\"1.5\"/><circle cx=\"8\" cy=\"8\" r=\"2.5\" fill=\"{}\"/>",
            if solid { colour } else { "#fff" },
            if solid { "#fff" } else { colour },
        ),
        Figure::Square => write!(
            out,
            "<rect x=\"2\" y=\"2\" width=\"12\" height=\"12\" fill=\"{colour}\"/>"
        ),
        Figure::Sign(c) => {
            letter(out, c.encode_utf8(&mut [0; 4]), 13, 12.5);
            Ok(())
        }
    };
    if done && matches!(figure, Figure::Box(_) | Figure::Flag) {
        let _ = write!(
            out,
            "<path d=\"M3.5 8.5l3 3 6-7.5\" fill=\"none\" stroke=\"{colour}\" \
             stroke-width=\"2.2\"/>"
        );
    }
    out.push_str("</svg>");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_name_the_right_figures() {
        let is = |n, f: Figure, c| assert!(figure(n) == (f, c), "{n}");
        is(3, Figure::Box(""), BLUE);
        is(8, Figure::Box(BANG), YELLOW);
        is(40, Figure::Path(STAR), BLUE);
        is(47, Figure::Path(CROSS), BLUE);
        is(59, Figure::Path(RIGHT), GREEN);
        is(68, Figure::Path(CROSS), GREEN);
        is(80, Figure::Path(RIGHT), YELLOW);
        is(83, Figure::Target { solid: false }, YELLOW);
        is(88, Figure::Path(CROSS), YELLOW);
        is(21, Figure::Sign('\u{1F4A1}'), GREY);
        is(121, Figure::Sign('\u{266A}'), GREY);
        is(143, Figure::Sign('\u{1F33B}'), GREY);
    }

    #[test]
    fn every_number_draws_something_whole() {
        for shape in (0..200).chain([u32::MAX]) {
            for done in [false, true] {
                let mut s = String::new();
                icon(&mut s, shape, done, "To <Do>");
                assert_eq!(s.is_empty(), shape == 0);
                assert!(shape == 0 || s.ends_with("</svg>") && s.contains("To &lt;Do&gt;"));
            }
        }
    }
}
