//! pandas 的表格：几列类型相同的存成一块，行名、列名另外存。

use std::ops::Range;
use std::sync::Arc;

use super::array::Array;
use super::machine::{Heap, Id, Node};
use crate::office::records::{Datum, Records};

/// 行名、列名。
enum Labels {
    /// 从几起，隔几个一个。
    Run(i64, i64, usize),
    Own(Box<Column>),
    /// 分好几级的：每一级的名字，和各行用第几个。
    Levels(Vec<(Labels, Array)>),
}

impl Labels {
    fn of(heap: &Heap, id: Id, deep: usize) -> Option<Labels> {
        let Node::Made { what, args, .. } = heap.get(id) else {
            return None;
        };
        if deep > 4 || !heap.name(*what).contains("._new_") {
            return None;
        }
        let args = heap.items(*args);
        let own = *args.get(1)?;
        let int = |k: &str| heap.int(heap.at(own, k)?);
        if let Some(stop) = int("stop") {
            let (start, step) = (int("start").unwrap_or(0), int("step").unwrap_or(1));
            let n = if step == 0 {
                0
            } else {
                (stop - start + step - step.signum()) / step
            };
            return Some(Labels::Run(start, step, usize::try_from(n).unwrap_or(0)));
        }
        if let Some(levels) = heap.at(own, "levels") {
            let codes = heap.at(own, "codes").or(heap.at(own, "labels"))?;
            let all = heap.items(levels).iter().zip(heap.items(codes));
            let all =
                all.map(|(l, c)| Some((Labels::of(heap, *l, deep + 1)?, Array::of(heap, *c)?)));
            return Some(Labels::Levels(all.collect::<Option<_>>()?));
        }
        Some(Labels::Own(Box::new(Column::of(
            heap,
            heap.at(own, "data")?,
        )?)))
    }

    fn len(&self) -> usize {
        match self {
            Labels::Run(_, _, n) => *n,
            Labels::Own(c) => c.len(),
            Labels::Levels(all) => all.first().map_or(0, |l| l.1.len()),
        }
    }

    fn show(&self, heap: &Heap, i: usize) -> Datum {
        match self {
            Labels::Run(a, k, _) => Datum::int(a + k * i as i64),
            Labels::Own(c) => c.show(heap, i),
            Labels::Levels(all) => {
                let own = all.iter().map(|(l, codes)| {
                    let n = codes.whole(i, heap).and_then(|n| usize::try_from(n).ok());
                    n.map_or_else(String::new, |n| l.show(heap, n).text)
                });
                Datum::text(own.collect::<Vec<_>>().join(" / "))
            }
        }
    }
}

/// 一列。
enum Column {
    Plain(Array),
    /// 带时区的时间，存的是世界时。
    Utc(Array),
    /// 哪几格是空的，另外记着。
    Masked(Array, Array),
    /// 分类：第几类，和各类的名字。
    Sorts(Array, Box<Labels>),
}

impl Column {
    fn of(heap: &Heap, id: Id) -> Option<Column> {
        if let Some(a) = Array::of(heap, id) {
            return Some(Column::Plain(a));
        }
        let Node::Made { state, args, .. } = heap.get(id) else {
            return None;
        };
        if let Some(s) = *state
            && let (Some(data), Some(mask)) = (heap.at(s, "_data"), heap.at(s, "_mask"))
        {
            return Some(Column::Masked(
                Array::of(heap, data)?,
                Array::of(heap, mask)?,
            ));
        }
        // 数组和说明类型的东西，不同版本的 pandas 放的次序不一样：在里面找。
        let mut arrays: Vec<(Id, Array)> = Vec::new();
        let mut sorts = None;
        let mut zoned = false;
        let mut left: Vec<(Id, usize)> = vec![(*args, 0)];
        left.extend(state.map(|s| (s, 0)));
        while let Some((id, deep)) = left.pop() {
            if let Some(a) = Array::of(heap, id) {
                if arrays.iter().all(|a| a.0 != id) {
                    arrays.push((id, a));
                }
                continue;
            }
            match heap.get(id) {
                Node::Tuple(v) | Node::List(v) if deep < 4 && v.len() < 16 => {
                    left.extend(v.iter().map(|i| (*i, deep + 1)));
                }
                Node::Dict(p) if deep < 4 && p.len() < 16 => {
                    left.extend(p.iter().map(|p| (p.1, deep + 1)));
                }
                Node::Made { what, state, .. } => {
                    let name = heap.name(*what);
                    if name.ends_with("CategoricalDtype")
                        && let Some(c) = state.and_then(|s| heap.at(s, "categories"))
                    {
                        sorts = Labels::of(heap, c, 0);
                    }
                    zoned |= name.ends_with("DatetimeTZDtype");
                }
                _ => {}
            }
        }
        if arrays.len() != 1 {
            return None;
        }
        let a = arrays.pop()?.1;
        Some(match sorts {
            Some(s) if a.dtype.kind == 'i' => Column::Sorts(a, Box::new(s)),
            _ if zoned => Column::Utc(a),
            _ => Column::Plain(a),
        })
    }

    fn array(&self) -> &Array {
        match self {
            Column::Plain(a) | Column::Utc(a) | Column::Masked(a, _) | Column::Sorts(a, _) => a,
        }
    }

    fn len(&self) -> usize {
        self.array().len()
    }

    fn show(&self, heap: &Heap, i: usize) -> Datum {
        if i >= self.len() {
            return Datum::default();
        }
        match self {
            Column::Plain(a) => a.show(heap, i),
            Column::Utc(a) => match a.show(heap, i) {
                d if d.text.starts_with("NULL") => d,
                d => Datum::text(format!("{} UTC", d.text)),
            },
            Column::Masked(a, mask) => match &*mask.show(heap, i).text {
                "true" => Datum::null(),
                _ => a.show(heap, i),
            },
            Column::Sorts(a, sorts) => match a.whole(i, heap).and_then(|n| usize::try_from(n).ok())
            {
                Some(n) => sorts.show(heap, n),
                None => Datum::null(),
            },
        }
    }
}

/// 一块：里面的第几行是这一列。
struct Place {
    block: usize,
    row: usize,
}

pub(super) struct Frame {
    heap: Arc<Heap>,
    heads: Vec<String>,
    blocks: Vec<Column>,
    /// 每一列在哪儿；认不得的是空的。
    places: Vec<Option<Place>>,
    index: Option<Labels>,
    count: usize,
    /// 有几列没有认出来。
    pub lost: usize,
}

/// 名字 `id` 是不是 pandas 的 `kind`（DataFrame、Series）。
pub(super) fn is(heap: &Heap, id: Id, kind: &str) -> bool {
    if !matches!(heap.get(id), Node::Made { .. }) {
        return false;
    }
    let name = super::class(heap, id);
    name.starts_with("pandas.") && name.rsplit('.').next() == Some(kind)
}

impl Frame {
    pub fn of(heap: &Arc<Heap>, id: Id) -> Option<Frame> {
        let series = is(heap, id, "Series");
        if !series && !is(heap, id, "DataFrame") {
            return None;
        }
        let Node::Made {
            state: Some(state), ..
        } = heap.get(id)
        else {
            return None;
        };
        let state = *state;
        let manager = heap.at(state, "_mgr").or(heap.at(state, "_data"))?;
        let Node::Made {
            args, state: inner, ..
        } = heap.get(manager)
        else {
            return None;
        };
        // 每一块：值、占着哪几列。
        let mut parts: Vec<(Id, Option<Id>)> = Vec::new();
        let axes;
        if let [first, second] = heap.items(*args) {
            let blocks = heap.items(*first);
            let blocks = if blocks.is_empty() {
                std::slice::from_ref(first)
            } else {
                blocks
            };
            axes = match heap.items(*second) {
                [] => vec![*second],
                v => v.to_vec(),
            };
            for b in blocks {
                let Node::Made { args, .. } = heap.get(*b) else {
                    continue;
                };
                let own = heap.items(*args);
                parts.push((*own.first()?, own.get(1).copied()));
            }
        } else {
            // 1.3 以前的写法。
            let all = heap.items((*inner)?);
            let extra = heap.at(*all.get(3)?, "0.14.1")?;
            axes = heap.items(heap.at(extra, "axes")?).to_vec();
            for b in heap.items(heap.at(extra, "blocks")?) {
                parts.push((heap.at(*b, "values")?, heap.at(*b, "mgr_locs")));
            }
        }
        let mut axes = axes.into_iter().map(|a| Labels::of(heap, a, 0));
        let names = if series { None } else { axes.next()? };
        let index = axes.next()?;
        let columns = names.as_ref().map_or(1, Labels::len);
        let mut places: Vec<Option<Place>> = (0..columns).map(|_| None).collect();
        let mut blocks = Vec::new();
        let mut count = index.as_ref().map(Labels::len);
        for (values, at) in parts {
            let Some(column) = Column::of(heap, values) else {
                continue;
            };
            let a = column.array();
            let (rows, long) = match a.dims[..] {
                [r, n] => (r, n),
                _ => (1, a.len()),
            };
            count = Some(count.unwrap_or(long).max(long));
            for r in 0..rows {
                let to = match at.filter(|_| !series) {
                    None => Some(r),
                    Some(at) => position(heap, at, r),
                };
                if let Some(p) = to.and_then(|t| places.get_mut(t)) {
                    *p = Some(Place {
                        block: blocks.len(),
                        row: r,
                    });
                }
            }
            blocks.push(column);
        }
        let named = heap.at(state, "_name").or(heap.at(state, "name"));
        let mut heads = vec![String::new()];
        for i in 0..columns {
            heads.push(match &names {
                Some(n) => n.show(heap, i).text,
                None => named.and_then(|n| heap.text(n)).unwrap_or("0").to_owned(),
            });
        }
        Some(Frame {
            heads,
            blocks,
            lost: places.iter().filter(|p| p.is_none()).count(),
            places,
            index,
            count: count.unwrap_or(0),
            heap: Arc::clone(heap),
        })
    }

    pub fn size(&self) -> (usize, usize) {
        (self.count, self.places.len())
    }

    fn cell(&self, row: usize, column: usize) -> Datum {
        let heap = &self.heap;
        if column == 0 {
            return match &self.index {
                Some(l) => l.show(heap, row),
                None => Datum::int(row as i64),
            };
        }
        let Some(p) = self.places.get(column - 1).and_then(Option::as_ref) else {
            return Datum::faint("?");
        };
        let own = &self.blocks[p.block];
        let a = own.array();
        let at = match a.dims[..] {
            [_, n] if !a.fortran => p.row * n + row,
            [r, _] => row * r + p.row,
            _ => row,
        };
        own.show(heap, at)
    }
}

/// 一块里的第 `r` 行是第几列：写成 `slice(0, 3, 1)` 或者一个个列出来。
fn position(heap: &Heap, at: Id, r: usize) -> Option<usize> {
    if let Some(a) = Array::of(heap, at) {
        return usize::try_from(a.whole(r, heap)?).ok();
    }
    let Node::Made { args, .. } = heap.get(at) else {
        return None;
    };
    let own: Vec<Option<i64>> = heap.items(*args).iter().map(|v| heap.int(*v)).collect();
    let start = own.first().copied().flatten().unwrap_or(0);
    let step = own.get(2).copied().flatten().unwrap_or(1);
    usize::try_from(start + step * r as i64).ok()
}

impl Records for Frame {
    fn heads(&self) -> &[String] {
        &self.heads
    }

    fn count(&self) -> u64 {
        self.count as u64
    }

    fn read(&self, from: u64, n: usize, cols: Range<usize>, _: bool) -> Vec<Vec<Datum>> {
        let from = usize::try_from(from).unwrap_or(usize::MAX).min(self.count);
        (from..(from + n).min(self.count))
            .map(|r| cols.clone().map(|c| self.cell(r, c)).collect())
            .collect()
    }
}
