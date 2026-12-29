//! 乐谱里的反复：把一小节一小节的谱排成实际演奏的先后。

/// 一小节带着的反复记号。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bar {
    /// 反复从这里开始。
    pub start: bool,
    /// 到这里反复，一共几遍；没有的是零。
    pub times: usize,
    /// 第几遍才走这里。
    pub endings: Vec<usize>,
    pub segno: bool,
    pub coda: bool,
    pub fine: bool,
    pub to_coda: bool,
    pub from_top: bool,
    pub from_segno: bool,
}

/// 最多排这么多小节。
const MOST: usize = 20_000;

/// 依次演奏哪一小节，和这是第几遍。
pub fn order(bars: &[Bar]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    // 反复回到哪里、现在第几遍、有没有从头或者从记号再来过。
    let (mut i, mut back, mut pass, mut again) = (0, 0, 1, false);
    let mut housed = false;
    while let Some(b) = bars.get(i).filter(|_| out.len() < MOST) {
        if b.start && back != i {
            (back, pass) = (i, 1);
        }
        if b.endings.is_empty() {
            if housed {
                (back, pass) = (i, 1);
            }
            housed = false;
        } else {
            // 从头再来的，直接走最后一遍的。
            let want = if again { last(bars, i) } else { pass };
            if !b.endings.contains(&want) {
                i += 1;
                continue;
            }
            housed = true;
        }
        out.push((i, pass));
        if again {
            if b.fine {
                break;
            }
            let coda = || (i + 1..bars.len()).find(|n| bars[*n].coda);
            if let Some(c) = Some(()).filter(|()| b.to_coda).and_then(|()| coda()) {
                (i, back, pass, housed) = (c, c, 1, false);
                continue;
            }
        } else if b.times > 0 {
            let more = match b.endings.is_empty() {
                true => pass < b.times,
                false => pass < last(bars, i).max(b.times),
            };
            if more {
                pass += 1;
                i = back;
                housed = false;
                continue;
            }
            (back, pass) = (i + 1, 1);
        }
        if !again && (b.from_top || b.from_segno) {
            let to = (0..=i).rev().find(|n| b.from_segno && bars[*n].segno);
            let to = to.unwrap_or(0);
            (i, back, pass, again, housed) = (to, to, 1, true, false);
            continue;
        }
        i += 1;
    }
    out
}

/// 挨在一起的几个跳房子里，最后是第几遍。
fn last(bars: &[Bar], i: usize) -> usize {
    let in_house = |b: &&Bar| !b.endings.is_empty();
    let after = bars[i..].iter().take_while(in_house);
    let before = bars[..i].iter().rev().take_while(in_house);
    let all = after.chain(before).flat_map(|b| &b.endings);
    all.copied().max().unwrap_or(1)
}
