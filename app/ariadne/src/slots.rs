//! 固定的几个位置轮流用。同一样东西一直待在同一个位置，挪动时只改坐标，
//! 显卡里的贴图不用重传；露出来的多了才添位置。

use std::rc::Rc;

use slint::{Image, Model, ModelRc, VecModel};

use crate::Leaf;

pub struct Slots<K> {
    /// 放着什么，图是第几版（0 是还没有图）。
    keys: Vec<(Option<K>, u64)>,
    leaves: Rc<VecModel<Leaf>>,
    prints: Rc<VecModel<Image>>,
}

impl<K> Default for Slots<K> {
    fn default() -> Slots<K> {
        Slots {
            keys: Vec::new(),
            leaves: Rc::default(),
            prints: Rc::default(),
        }
    }
}

impl<K: Copy + PartialEq> Slots<K> {
    pub fn leaves(&self) -> ModelRc<Leaf> {
        ModelRc::from(Rc::clone(&self.leaves))
    }

    pub fn prints(&self) -> ModelRc<Image> {
        ModelRc::from(Rc::clone(&self.prints))
    }

    /// `picture` 给出一样东西现在的图和它的版本；版本没变就不动它。
    pub fn set(&mut self, items: &[(K, Leaf)], picture: impl Fn(K) -> Option<(u64, Image)>) {
        let mut placed = vec![false; items.len()];
        for (i, slot) in self.keys.iter_mut().enumerate() {
            let at = slot
                .0
                .and_then(|k| items.iter().position(|(have, _)| *have == k));
            match at.filter(|&j| !placed[j]) {
                Some(j) => {
                    placed[j] = true;
                    show(&self.leaves, i, items[j].1.clone());
                }
                None => slot.0 = None,
            }
        }
        for ((k, leaf), _) in items.iter().zip(&placed).filter(|(_, done)| !**done) {
            let i = match self.keys.iter().position(|s| s.0.is_none()) {
                Some(i) => i,
                None => {
                    self.keys.push((None, 0));
                    self.leaves.push(Leaf::default());
                    self.prints.push(Image::default());
                    self.keys.len() - 1
                }
            };
            // 换了东西，旧图先拿掉，免得闪一下别的内容。
            if self.keys[i].1 != 0 {
                self.prints.set_row_data(i, Image::default());
            }
            self.keys[i] = (Some(*k), 0);
            show(&self.leaves, i, leaf.clone());
        }
        for (i, slot) in self.keys.iter_mut().enumerate() {
            match slot.0 {
                Some(k) => {
                    if let Some((version, image)) = picture(k).filter(|(v, _)| *v != slot.1) {
                        slot.1 = version;
                        self.prints.set_row_data(i, image);
                    }
                }
                None => {
                    if slot.1 != 0 {
                        slot.1 = 0;
                        self.prints.set_row_data(i, Image::default());
                    }
                    show(&self.leaves, i, Leaf::default());
                }
            }
        }
    }
}

/// 一样的就不写，界面少动一次。
fn show<T: Clone + PartialEq + 'static>(m: &VecModel<T>, i: usize, v: T) {
    if m.row_data(i).as_ref() != Some(&v) {
        m.set_row_data(i, v);
    }
}

/// 把模型改成 `rows` 的样子，一样的行不动。
pub fn sync<T: Clone + PartialEq + 'static>(m: &VecModel<T>, rows: Vec<T>) {
    let n = rows.len();
    while m.row_count() > n {
        m.remove(m.row_count() - 1);
    }
    for (i, r) in rows.into_iter().enumerate() {
        if i < m.row_count() {
            show(m, i, r);
        } else {
            m.push(r);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaf(x: f32) -> Leaf {
        Leaf {
            x,
            shown: true,
            ..Leaf::default()
        }
    }

    #[test]
    fn things_stay_where_they_are() {
        let mut s = Slots::default();
        let none = |_: u32| None;
        s.set(&[(1, leaf(0.0)), (2, leaf(10.0)), (3, leaf(20.0))], none);
        // 往前走一步：1 走了，4 用它空出来的位置，2 和 3 没动。
        s.set(&[(2, leaf(0.0)), (3, leaf(10.0)), (4, leaf(20.0))], none);
        let keys: Vec<_> = s.keys.iter().map(|k| k.0).collect();
        assert_eq!(keys, [Some(4), Some(2), Some(3)]);
        let xs: Vec<_> = s.leaves.iter().map(|l| l.x).collect();
        assert_eq!(xs, [20.0, 0.0, 10.0]);
        s.set(&[(3, leaf(5.0))], none);
        let shown: Vec<_> = s.leaves.iter().map(|l| l.shown).collect();
        assert_eq!(shown, [false, false, true]);
    }

    #[test]
    fn rows_grow_and_shrink() {
        let m = VecModel::from(vec![1, 2, 3]);
        sync(&m, vec![1, 5]);
        assert_eq!(m.iter().collect::<Vec<_>>(), [1, 5]);
        sync(&m, vec![1, 5, 7, 8]);
        assert_eq!(m.iter().collect::<Vec<_>>(), [1, 5, 7, 8]);
    }
}
