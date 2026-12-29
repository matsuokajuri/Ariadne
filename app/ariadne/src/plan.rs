//! 图纸和地图上的字：查找时停在哪儿、亮着哪些。位置都按画面的几分之几记。

use ariadne_read::words::{How, Needle};
use specular_anim::Waker;

use crate::seek::{Finding, Hit, Spot};
use crate::sharp::Sheet;

/// 左、上、右、下。
pub type Area = [f64; 4];

/// 画面上的一段字，或者一个链接。
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub text: String,
    pub area: Area,
}

struct Place {
    at: usize,
    area: Area,
}

impl Hit for Place {
    fn at(&self) -> usize {
        self.at
    }
}

/// 正在一份图纸里找字。
pub struct Plan {
    pages: u32,
    wake: Waker,
    finding: Option<Finding<Place>>,
    /// 停着的那一处在别的一张上，正翻过去。
    pub due: bool,
}

impl Plan {
    pub fn new(pages: u32, wake: Waker) -> Plan {
        Plan {
            pages,
            wake,
            finding: None,
            due: false,
        }
    }

    /// 每一张都找，从正看着的那张开始。关掉的图层不找。
    pub fn find(&mut self, text: &str, how: How, sheet: &Sheet, page: u32) {
        let from = match self.finding.take() {
            Some(f) => f.resume(),
            None => Spot { page, at: 0 },
        };
        let sheet = sheet.clone();
        let seek = move |page: u32, what: &Needle, _: &_| {
            let all = sheet.words(page);
            let hits = all.iter().enumerate();
            let hits = hits.filter(|(_, w)| what.within(&w.text));
            let hits = hits.map(|(at, w)| Place { at, area: w.area });
            Some((hits.collect(), !all.is_empty()))
        };
        self.finding = Finding::start(text, how, from, self.pages, &self.wake, seek);
    }

    /// 收下后台找到的。返回是不是刚知道该停在哪一处。
    pub fn take(&mut self) -> bool {
        self.finding.as_mut().is_some_and(Finding::take)
    }

    /// 下一处、上一处；返回是不是绕过了头。
    pub fn step(&mut self, forward: bool) -> Option<bool> {
        self.finding.as_mut()?.step(forward)
    }

    /// 停着的是哪一张的哪儿。
    pub fn stop(&self) -> Option<(u32, Area)> {
        let (page, p) = self.finding.as_ref()?.stop()?;
        Some((page, p.area))
    }

    /// 这一张上找到的。
    pub fn on(&self, page: u32) -> impl Iterator<Item = Area> {
        let all = self.finding.as_ref().map_or(&[][..], |f| f.on(page));
        all.iter().map(|p| p.area)
    }

    pub fn said(&self) -> (String, bool) {
        self.finding
            .as_ref()
            .map_or_else(Default::default, |f| (f.said(), f.now().is_some()))
    }

    #[cfg(feature = "script")]
    pub fn busy(&self) -> bool {
        self.finding.as_ref().is_some_and(Finding::busy)
    }
}

/// `at` 指着的那一个：几个叠在一起的，要最小的。
pub fn at(all: Vec<Word>, at: (f64, f64)) -> Option<Word> {
    let size = |a: &Area| (a[2] - a[0]) * (a[3] - a[1]);
    let on = |a: &Area| (a[0]..=a[2]).contains(&at.0) && (a[1]..=a[3]).contains(&at.1);
    let all = all.into_iter().filter(|w| on(&w.area));
    all.min_by(|a, b| size(&a.area).total_cmp(&size(&b.area)))
}

/// 从上往下、从左往右排：高低差不多的算一行。
pub fn sorted(mut all: Vec<Word>) -> Vec<Word> {
    /// 整张图上下分成多少行。
    const ROWS: f64 = 400.0;
    let key = |w: &Word| {
        let [x0, y0, _, y1] = w.area;
        ((y0 + y1) / 2.0 * ROWS).round() as i64 * 1_000_000 + (x0 * 100_000.0) as i64
    };
    all.sort_by_key(key);
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str, area: Area) -> Word {
        Word {
            text: text.into(),
            area,
        }
    }

    #[test]
    fn reads_across_then_down() {
        let all = vec![
            word("三", [0.1, 0.5, 0.2, 0.52]),
            word("二", [0.6, 0.1001, 0.7, 0.12]),
            word("一", [0.1, 0.1, 0.2, 0.12]),
        ];
        let all = sorted(all);
        let names: Vec<&str> = all.iter().map(|w| w.text.as_str()).collect();
        assert_eq!(names, ["一", "二", "三"]);
    }

    #[test]
    fn the_smallest_one_under_the_pointer() {
        let all = || {
            vec![
                word("框", [0.0, 0.0, 1.0, 1.0]),
                word("字", [0.4, 0.4, 0.6, 0.5]),
            ]
        };
        assert_eq!(at(all(), (0.5, 0.45)).unwrap().text, "字");
        assert_eq!(at(all(), (0.1, 0.1)).unwrap().text, "框");
        assert!(at(all(), (1.5, 0.1)).is_none());
    }
}
