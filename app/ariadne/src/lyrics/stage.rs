//! 哪几句在唱、下一句是什么，照搬自作者的另一个项目 Lyriplume（MIT 许可证）。
//!
//! 平常一句一句来。两个人同时唱不同的词时，两句都亮着，各占一排，到他们分开为止；
//! 新的一句只换掉同一个人的那一排。

use std::collections::HashMap;

use super::{Line, motion};

/// 从 `at` 秒开始，上面一排和下面一排各是第几句。
#[derive(Clone, Debug, PartialEq)]
pub struct Stage {
    pub at: f64,
    /// 正唱的。
    pub top: usize,
    pub bottom: Option<usize>,
    /// 下面那句也在唱；不然它是下一句。
    pub both: bool,
}

/// 两个人的两句重叠这么久（秒）、占短的那句这么多，才算一起唱；再短是一句的尾音拖进了下一句。
const TOGETHER: (f64, f64) = (0.5, 0.3);
/// 有的文件把对唱的两个人都记成一个人，这时要重叠得更久才算。
const SAME_SINGER: (f64, f64) = (1.2, 0.4);
/// 前后差这么一点就是同时开始的。
const SAME_START: f64 = 0.3;
/// 一句唱完前这么久，它那一排就算空出来了。
const ROW: f64 = 0.5;
/// 下面那句唱完，等最后一个词落定就换成下一句；下一句露不了这么久就不换。
const SETTLE: f64 = motion::RELEASE;
const LEAST: f64 = 0.6;

/// 整首歌要依次显示的样子。
pub fn build(lines: &[Line]) -> Vec<Stage> {
    let rows = Rows::of(lines);
    let mut all = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let Some(part) = rows.part[i] else {
            all.push(Stage {
                at: lines[i].at,
                top: i,
                bottom: rows.coming(lines, i + 1),
                both: false,
            });
            i += 1;
            continue;
        };
        let more = rows.part[i..].iter();
        let end = i + more.take_while(|p| **p == Some(part)).count();
        rows.section(&mut all, lines, i, end);
        i = end;
    }
    all
}

/// `t` 秒时是第几个；还没到第一个也算第一个。
pub fn find(stages: &[Stage], t: f64) -> usize {
    stages.partition_point(|s| s.at <= t).saturating_sub(1)
}

/// 每句分在哪一排。
#[derive(Default)]
struct Rows<'a> {
    /// 上面（0）还是下面（1）一排。
    row: Vec<usize>,
    /// 是第几段一起唱的；自己唱的没有。
    part: Vec<Option<usize>>,
    parts: usize,
    /// 正开着的这一段里，上下两排各是第几句。
    shown: [Option<usize>; 2],
    /// 每个人用的是哪一排。
    own: HashMap<&'a str, usize>,
}

impl<'a> Rows<'a> {
    fn of(lines: &'a [Line]) -> Rows<'a> {
        let mut all = Rows {
            row: vec![0; lines.len()],
            part: vec![None; lines.len()],
            ..Rows::default()
        };
        let mut i = 0;
        while i < lines.len() {
            if all.shown != [None, None] {
                if goes_on(lines, all.shown, i) {
                    all.place(lines, i, all.choose(lines, i));
                    i += 1;
                    continue;
                }
                all.shown = [None, None];
                all.own.clear();
            }
            let Some(with) = companion(lines, i) else {
                i += 1;
                continue;
            };
            all.parts += 1;
            // 先唱的在上面；同时开始的，按文件里谁在前，不管差的那几毫秒。
            let swap = lines[with].at - lines[i].at <= SAME_START
                && with == i + 1
                && order(&lines[with].singer) < order(&lines[i].singer);
            all.place(lines, i, usize::from(swap));
            if swap {
                i = with;
                all.place(lines, i, 0);
            }
            i += 1;
        }
        all
    }

    fn place(&mut self, lines: &'a [Line], i: usize, row: usize) {
        self.row[i] = row;
        self.part[i] = Some(self.parts);
        self.shown[row] = Some(i);
        if !lines[i].singer.is_empty() {
            self.own.insert(&lines[i].singer, row);
        }
    }

    fn choose(&self, lines: &[Line], i: usize) -> usize {
        let free = |row: usize| self.shown[row].is_none_or(|l| lines[l].end <= lines[i].at + ROW);
        if let Some(own) = self.own.get(&*lines[i].singer).filter(|r| free(**r)) {
            return *own;
        }
        match (free(0), free(1)) {
            (true, false) => 0,
            (false, true) => 1,
            // 三句一起：换掉先唱完的。
            _ => match self.shown {
                [_, None] => 1,
                [Some(a), Some(b)] if lines[b].end < lines[a].end => 1,
                _ => 0,
            },
        }
    }

    /// 第 `next` 句之前露在下面的是哪一句：两句同时开始时，是要到上面去的那句。
    fn coming(&self, lines: &[Line], next: usize) -> Option<usize> {
        let after = next + 1;
        if next >= lines.len() {
            return None;
        }
        let pair = after < lines.len()
            && self.part[next].is_some()
            && self.part[next] == self.part[after]
            && (self.row[next], self.row[after]) == (1, 0)
            && lines[after].at - lines[next].at <= SAME_START;
        Some(if pair { after } else { next })
    }

    /// 一起唱的一段。
    fn section(&self, all: &mut Vec<Stage>, lines: &[Line], first: usize, end: usize) {
        let mut shown: [Option<usize>; 2] = [None, None];
        let mut i = first;
        while i < end {
            let at = lines[i].at;
            self.make_room(all, lines, shown, Some(at), i);
            shown[self.row[i]] = Some(i);
            i += 1;
            if i < end && self.row[i] != self.row[i - 1] && lines[i].at - at <= SAME_START {
                shown[self.row[i]] = Some(i);
                i += 1;
            }
            let both = shown[1].is_some_and(|b| lines[b].end + SETTLE > at);
            all.push(Stage {
                at,
                // 一段的头一句总在上面。
                top: shown[0].unwrap_or(first),
                bottom: if both {
                    shown[1]
                } else {
                    self.coming(lines, i)
                },
                both,
            });
        }
        self.make_room(all, lines, shown, lines.get(end).map(|l| l.at), end);
    }

    /// 下面那句唱完了，离 `until` 还早，就换成下一句。
    fn make_room(
        &self,
        all: &mut Vec<Stage>,
        lines: &[Line],
        shown: [Option<usize>; 2],
        until: Option<f64>,
        next: usize,
    ) {
        let Some(last) = all.last().filter(|s| s.both && s.bottom == shown[1]) else {
            return;
        };
        let (Some(b), Some(until)) = (last.bottom, until) else {
            return;
        };
        let free = lines[b].end + SETTLE;
        if free + LEAST <= until && free > last.at {
            let top = last.top;
            all.push(Stage {
                at: free,
                top,
                bottom: self.coming(lines, next),
                both: false,
            });
        }
    }
}

fn goes_on(lines: &[Line], shown: [Option<usize>; 2], i: usize) -> bool {
    let all = || shown.into_iter().flatten().map(|l| &lines[l]);
    all().any(|l| together(l, &lines[i]))
        || all().any(|l| l.end > lines[i].at) && companion(lines, i).is_some()
}

/// 后面头一句和第 `i` 句一起唱的。
fn companion(lines: &[Line], i: usize) -> Option<usize> {
    let after = lines.iter().enumerate().skip(i + 1);
    let mut near = after.take_while(|(_, l)| l.at < lines[i].end);
    near.find(|(_, l)| together(&lines[i], l)).map(|(k, _)| k)
}

fn together(a: &Line, b: &Line) -> bool {
    let over = a.end.min(b.end) - b.at;
    let short = (a.end - a.at).min(b.end - b.at);
    let share = if short <= 0.0 { 0.0 } else { over / short };
    let named = !a.singer.is_empty() && !b.singer.is_empty();
    if named && a.singer != b.singer {
        return over >= TOGETHER.0 && share >= TOGETHER.1;
    }
    // 没写谁唱的，同时开始的两句是原文和翻译，不是两个人。
    (!a.singer.is_empty() || a.at < b.at) && over >= SAME_SINGER.0 && share >= SAME_SINGER.1
}

/// 苹果把唱的人记成 v1、v2、v1000（大家一起）。
fn order(singer: &str) -> u32 {
    let n = singer.get(1..).and_then(|s| s.parse().ok());
    n.unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(lines: &[(&str, f64, f64, &str)]) -> Vec<String> {
        let all: Vec<Line> = lines
            .iter()
            .map(|(name, at, end, singer)| Line {
                at: *at,
                end: *end,
                text: (*name).to_owned(),
                singer: (*singer).to_owned(),
                ..Line::default()
            })
            .collect();
        let name = |i: usize| all[i].text.clone();
        let show = |s: &Stage| {
            let at = (s.at * 100.0).round() / 100.0;
            let below = s.bottom.map(name);
            let below = below.map(|b| format!("{} {b}", if s.both { "sung" } else { "next" }));
            format!("{at} {}|{}", name(s.top), below.as_deref().unwrap_or("-"))
        };
        build(&all).iter().map(show).collect()
    }

    #[test]
    fn one_voice_shows_the_current_and_the_next_line() {
        let t = told(&[
            ("A", 1.0, 4.0, "v1"),
            ("B", 4.0, 7.0, "v1"),
            ("C", 7.0, 9.0, "v2"),
        ]);
        assert_eq!(t, ["1 A|next B", "4 B|next C", "7 C|-"]);
        // 两个人重叠 0.4 秒、一个人重叠 1 秒，都只是尾音。
        let t = told(&[
            ("A", 1.0, 4.4, "v1"),
            ("B", 4.0, 8.0, "v2"),
            ("C", 7.0, 9.0, "v2"),
        ]);
        assert_eq!(t, ["1 A|next B", "4 B|next C", "7 C|-"]);
    }

    #[test]
    fn two_voices_keep_their_rows() {
        let t = told(&[
            ("A1", 1.0, 5.0, "v1"),
            ("B1", 3.0, 6.0, "v2"),
            ("A2", 5.0, 9.0, "v1"),
            ("B2", 7.0, 10.0, "v2"),
            ("A3", 9.0, 14.0, "v1"),
            ("B3", 11.0, 14.5, "v2"),
            ("C", 15.0, 18.0, "v1"),
        ]);
        assert_eq!(
            t,
            [
                "1 A1|next B1",
                "3 A1|sung B1",
                "5 A2|sung B1",
                "6.35 A2|next B2",
                "7 A2|sung B2",
                "9 A3|sung B2",
                "10.35 A3|next B3",
                "11 A3|sung B3",
                "15 C|-"
            ]
        );
    }

    #[test]
    fn lines_that_start_together_appear_together() {
        let want = ["1 X|next A", "4 A|sung B", "8 Y|-"];
        let t = told(&[
            ("X", 1.0, 4.0, "v1"),
            ("B", 4.0, 8.0, "v2"),
            ("A", 4.01, 8.0, "v1"),
            ("Y", 8.0, 9.0, "v1"),
        ]);
        assert_eq!(t, want);
        let t = told(&[
            ("X", 1.0, 4.0, "v1"),
            ("A", 4.0, 8.0, "v1"),
            ("B", 4.01, 8.0, "v2"),
            ("Y", 8.0, 9.0, "v1"),
        ]);
        assert_eq!(t, want);
    }

    #[test]
    fn a_finished_lower_line_makes_room() {
        let t = told(&[
            ("A", 1.0, 9.0, "v1"),
            ("B", 2.0, 4.0, "v2"),
            ("C", 9.0, 12.0, "v1"),
        ]);
        assert_eq!(t, ["1 A|next B", "2 A|sung B", "4.35 A|next C", "9 C|-"]);
        // 露一下就要换走的，不露。
        let t = told(&[
            ("A", 1.0, 9.0, "v1"),
            ("B", 2.0, 8.5, "v2"),
            ("C", 9.0, 12.0, "v1"),
        ]);
        assert_eq!(t, ["1 A|next B", "2 A|sung B", "9 C|-"]);
    }

    #[test]
    fn one_singer_needs_a_longer_overlap() {
        let t = told(&[
            ("A", 1.0, 6.0, "v1"),
            ("B", 3.0, 7.0, "v1"),
            ("C", 8.0, 9.0, "v1"),
        ]);
        assert_eq!(t, ["1 A|next B", "3 A|sung B", "7.35 A|next C", "8 C|-"]);
        let t = told(&[
            ("A", 1.0, 6.0, "v1"),
            ("B", 5.0, 9.0, "v1"),
            ("C", 9.0, 12.0, "v1"),
        ]);
        assert_eq!(t, ["1 A|next B", "5 B|next C", "9 C|-"]);
    }

    #[test]
    fn a_third_voice_replaces_the_line_that_ends_first() {
        let t = told(&[
            ("A", 1.0, 10.0, "v1"),
            ("B", 2.0, 6.0, "v2"),
            ("C", 4.0, 9.0, "v3"),
            ("D", 12.0, 13.0, "v1"),
        ]);
        let want = [
            "1 A|next B",
            "2 A|sung B",
            "4 A|sung C",
            "9.35 A|next D",
            "12 D|-",
        ];
        assert_eq!(t, want);
    }

    #[test]
    fn a_line_and_its_translation_are_not_a_duet() {
        let t = told(&[
            ("A", 1.0, 5.0, ""),
            ("T", 1.0, 5.0, ""),
            ("B", 5.0, 9.0, ""),
        ]);
        assert_eq!(t, ["1 A|next T", "1 T|next B", "5 B|-"]);
    }

    #[test]
    fn stages_are_found_by_time() {
        let at = |t| Stage {
            at: t,
            top: 0,
            bottom: None,
            both: false,
        };
        let all = [at(1.0), at(4.0), at(7.0)];
        let found = [0.0, 3.9, 4.0, 60.0].map(|t| find(&all, t));
        assert_eq!(found, [0, 0, 1, 2]);
    }
}
