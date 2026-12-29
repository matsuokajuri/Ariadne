//! 笔迹：一串点，有轻有重。粗细怎么随着轻重和快慢变，照各种笔的规律来，和原来的软件接近。

use std::collections::HashMap;
use std::fmt::Write as _;

use super::parts::{Cut, Frame};
use super::{Leaves, num, nums};

#[derive(Debug, Default, PartialEq)]
pub struct Stroke {
    pub at: Vec<[f64; 2]>,
    /// 按得多重。
    pub press: Vec<f64>,
    /// `0xAARRGGBB`。
    pub color: u32,
    pub size: f64,
    /// 笔的名字，不知道的是空的。
    pub pen: String,
}

/// 两个字节的差，最高一位是正负号。
fn step(raw: u16, one: f64) -> f64 {
    let v = f64::from(raw & 0x7FFF) / one;
    if raw & 0x8000 != 0 { -v } else { v }
}

impl Stroke {
    pub fn read(f: &Frame<'_>, pens: &HashMap<i32, String>) -> Option<Stroke> {
        let mut c = f.fixed.clone();
        let n = usize::from(c.u16()?);
        let mut s = Stroke {
            color: 0xFF1A_1A1A,
            size: 0.8,
            ..Stroke::default()
        };
        if n > 0 {
            s.points(&mut c, n, f.set.has(0))?;
        }
        // 没有名字、没有颜色的也画。
        let _ = s.looks(f, pens);
        Some(s)
    }

    fn points(&mut self, c: &mut Cut<'_>, n: usize, packed: bool) -> Option<()> {
        let mut p = [c.f64()?, c.f64()?];
        self.at.push(p);
        for _ in 1..n {
            p = match packed {
                true => [p[0] + step(c.u16()?, 32.0), p[1] + step(c.u16()?, 32.0)],
                false => [c.f64()?, c.f64()?],
            };
            self.at.push(p);
        }
        let mut w = c.f32()?;
        self.press.push(w);
        for _ in 1..n {
            w = match packed {
                true => w + step(c.u16()?, 4096.0),
                false => c.f32()?,
            };
            self.press.push(w);
        }
        Some(())
    }

    fn looks(&mut self, f: &Frame<'_>, pens: &HashMap<i32, String>) -> Option<()> {
        let mut c = f.more.clone();
        let mut name = None;
        for bit in 0..=7 {
            if !f.has.has(bit) {
                continue;
            }
            match bit {
                0 => name = Some(c.i32()?),
                1 => _ = c.i32()?,
                2 => self.color = c.u32()?,
                3 => self.size = c.f32()?.clamp(0.1, 2000.0),
                4 => _ = c.u8()?,
                7 => name = Some(c.i32()?).filter(|n| *n >= 0).or(name),
                // 有多少个写在别处。
                _ => break,
            }
            self.pen = name.and_then(|n| pens.get(&n)).cloned().unwrap_or_default();
        }
        Some(())
    }

    /// 每一段多粗。`None`：从头到尾一样粗。
    fn widths(&self) -> Option<Vec<f64>> {
        let press = |i: usize| self.press.get(i).copied().unwrap_or(0.5).clamp(0.0, 1.0);
        let size = self.size;
        let far = |i: usize| {
            let (a, b) = (self.at[i - 1], self.at[i]);
            (b[0] - a[0]).hypot(b[1] - a[1])
        };
        let all = 1..self.at.len();
        let pen = self.pen.to_lowercase();
        if self.color >> 24 != 0xFF || pen.contains("marker") || pen.contains("highlighter") {
            return None;
        }
        if pen.contains("pencil") {
            return Some(all.map(|i| size * (1.0 + press(i)) / 2.0).collect());
        }
        if pen.contains("fountain") || pen.contains("oblique") || pen.contains("brush") {
            // 往下拉的粗，横着走的细。
            let mut now = size * 0.5;
            let each = all.map(|i| {
                let long = far(i).max(1e-3);
                let down = ((self.at[i][1] - self.at[i - 1][1]) / long).max(-1.0);
                let raw = size / 3.0 + press(i) * size * 0.5;
                let to = (down * raw * 0.8 + raw) * 0.5;
                let most = if down > 0.0 { size / 4.0 } else { size / 2.0 };
                now += (to - now).clamp(-most, most);
                now = now.max((press(i) * 0.7 * size).max(size / 3.0));
                now
            });
            return Some(each.collect());
        }
        // 走得快的细。
        let quick = |d: f64| match d {
            d if d < 4.2 => 1.0,
            d if d < 9.5 => 1.0 - 0.4 * (d - 4.2) / 5.3,
            d if d < 35.0 => 0.6 - 0.5 * (d - 9.5) / 25.5,
            _ => 0.1,
        };
        let mut now = size * 0.75;
        let each = all.map(|i| {
            let to = ((quick(far(i)) + press(i)) * 0.5 * size + now) * 0.5;
            now = (now + (to - now).clamp(-1.0, 1.0)).max(size / 10.0);
            now
        });
        Some(each.collect())
    }

    pub fn write(&self, leaves: &mut Leaves, o: &mut String) {
        let Some(first) = self.at.first() else {
            return;
        };
        let part = |shift: u32| f64::from(self.color >> shift & 255) / 255.0;
        let color = nums(&[part(16), part(8), part(0)]);
        let marker = self.pen.to_lowercase().contains("highlighter");
        let state = leaves.state((self.color >> 24) as u8, marker);
        let _ = write!(o, "q /G{state} gs {color} RG ");
        if self.at.len() == 1 {
            let _ = writeln!(o, "{} w {1} m {1} l S Q", num(self.size), nums(first));
            return;
        }
        match self.widths() {
            None => {
                let _ = write!(o, "{} w {} m ", num(self.size), nums(first));
                for p in &self.at[1..] {
                    let _ = write!(o, "{} l ", nums(p));
                }
            }
            Some(each) => {
                // 差得看不出来的算一样粗，连成一笔。
                let fine = (self.size / 16.0).max(0.05);
                let mut now = -1.0;
                for (p, w) in self.at.windows(2).zip(each) {
                    let w = ((w / fine).round() * fine).max(fine);
                    if w != now {
                        if now > 0.0 {
                            o.push_str("S ");
                        }
                        let _ = write!(o, "{} w {} m ", num(w), nums(&p[0]));
                        now = w;
                    }
                    let _ = write!(o, "{} l ", nums(&p[1]));
                }
            }
        }
        o.push_str("S Q\n");
    }
}
