//! 1-2-3 第 3 版以后：`.wk3`、`.wk4` 和 97 以后的 `.123`。
//!
//! 一格写成行、第几张表、列。样子不跟着格子：数字格式按行另写，97 起连字体、颜色、列宽都存在
//! 一棵棵树里——“这么多张表里，这么多列，这么多行，都是这个”。

use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::sync::Arc;

use specular_core::Source;

use super::super::grid::Value;
use super::super::old::{f64_at, i16_at, u8_at, u16_at, u32_at};
use super::records::mix;
use super::tokens::{self, Grammar, Home, packed, small, ten};
use super::words::lmbcs;
use super::{Board, Look, MOST, MOST_SHEETS, Read, Records, Side, chars_wide, code_of, phrase};

/// 1-2-3 的 240 种颜色。
const COLORS: [u32; 240] = [
    0xFF_FFFF, 0xFF_EFCE, 0xFF_FFC2, 0xFF_FFD0, 0xE0_FFBF, 0xE0_FFDF, 0xE0_FFFF, 0xC2_EFFF,
    0xE0_F1FF, 0xE0_E0FF, 0xE8_E0FF, 0xF1_E0FF, 0xFF_E0FF, 0xFF_E0F5, 0xFF_E0E6, 0xFF_FFFF,
    0xFF_E1DC, 0xFF_E1B0, 0xFF_FF80, 0xF1_F1B4, 0xC2_FF91, 0xC1_FFD5, 0xC1_FFFF, 0xA1_E2FF,
    0xC0_E1FF, 0xBF_BFFF, 0xD2_BFFF, 0xE1_BFFF, 0xFF_C1FD, 0xFF_C0E4, 0xFF_C0CE, 0xF7_F7F7,
    0xFF_C0B6, 0xFF_C281, 0xFF_FF35, 0xF1_F180, 0x80_FF80, 0x82_FFCA, 0x80_FFFF, 0x82_E0FF,
    0x82_C0FF, 0x9F_9FFF, 0xC2_9FFF, 0xE2_9FFF, 0xFF_9FFF, 0xFF_9FCF, 0xFF_9FA9, 0xEF_EFEF,
    0xFF_9F9F, 0xFF_9F71, 0xFF_FF00, 0xE0_E074, 0x41_FF32, 0x42_FFC7, 0x42_FFFF, 0x00_BFFF,
    0x52_91EF, 0x80_80FF, 0xC0_82FF, 0xE0_81FF, 0xFF_7FFF, 0xFF_82C2, 0xFF_82A0, 0xE1_E1E1,
    0xFF_8080, 0xFF_8141, 0xFF_E118, 0xE1_E140, 0x00_FF00, 0x00_FFB2, 0x00_FFFF, 0x00_A1E0,
    0x21_81FF, 0x61_81FF, 0xA1_60FF, 0xC0_62FF, 0xFF_5FFF, 0xFF_60AF, 0xFF_6088, 0xD2_D2D2,
    0xFF_4040, 0xFF_421E, 0xFF_BF18, 0xE1_E100, 0x00_E100, 0x00_E1AD, 0x00_E0E0, 0x00_82BF,
    0x00_80FF, 0x41_81FF, 0x82_42FF, 0xC1_40FF, 0xFF_42F9, 0xFF_40A0, 0xFF_4070, 0xC0_C0C0,
    0xFF_1F35, 0xFF_1F10, 0xFF_8100, 0xBF_BF00, 0x00_C200, 0x00_C196, 0x00_C1C2, 0x41_81C0,
    0x00_62E1, 0x41_41FF, 0x42_00FF, 0xC2_00FF, 0xFF_22FF, 0xF5_2B97, 0xFF_2259, 0xB2_B2B2,
    0xE0_1F25, 0xE1_2000, 0xE2_6200, 0xA1_A100, 0x00_A000, 0x00_9F82, 0x00_8080, 0x00_60A0,
    0x00_41C2, 0x00_21BF, 0x41_00C2, 0x81_00FF, 0xFF_00FF, 0xFF_0080, 0xFF_0041, 0xA2_A2A2,
    0xC2_0000, 0xFF_0000, 0xBF_4100, 0x80_8000, 0x00_8000, 0x00_8250, 0x00_6062, 0x00_4080,
    0x00_1FE2, 0x40_40C2, 0x40_00A2, 0x60_00A1, 0xE0_00E0, 0xDF_007F, 0xC2_0041, 0x8F_8F8F,
    0xA0_0000, 0xE1_0000, 0xA1_3F00, 0x62_6200, 0x00_6000, 0x00_603C, 0x00_4041, 0x00_2F80,
    0x00_00FF, 0x20_20A0, 0x22_00A1, 0x40_0080, 0xA1_009F, 0xC0_007F, 0x9F_000F, 0x80_8080,
    0x60_0000, 0xC2_1212, 0x82_4200, 0x42_4200, 0x00_4200, 0x00_4023, 0x00_323F, 0x00_2060,
    0x00_20C2, 0x22_22C0, 0x00_0080, 0x1F_007F, 0x80_0080, 0x82_0040, 0x80_0000, 0x5F_5F5F,
    0x40_0000, 0xA1_1F12, 0x60_4200, 0x21_2100, 0x00_2100, 0x00_201F, 0x00_2041, 0x00_204F,
    0x00_00E0, 0x00_00A1, 0x00_0061, 0x1F_0062, 0x40_005F, 0x62_0042, 0x62_0012, 0x4F_4F4F,
    0x20_0000, 0x62_2100, 0x41_2000, 0x10_1000, 0x00_1000, 0x00_120C, 0x00_121F, 0x00_1040,
    0x00_00C2, 0x00_00AF, 0x00_004F, 0x00_0040, 0x20_0042, 0x40_0040, 0x41_0012, 0x40_4040,
    0xD0_B1A1, 0xE0_A175, 0xD2_B06A, 0xC0_C27C, 0x82_C168, 0x81_C097, 0x7F_C2BC, 0x71_B2CF,
    0xB1_B1D2, 0x9F_9FE0, 0xC0_A1E0, 0xE2_9FDE, 0xEF_91EB, 0xE2_9FC8, 0xF1_8FBC, 0x2F_2F2F,
    0x7F_604F, 0xA1_6252, 0x80_6210, 0x82_823F, 0x3F_621F, 0x3C_613E, 0x37_605E, 0x10_4160,
    0x42_4282, 0x62_60A1, 0x62_4181, 0x60_3181, 0x60_2162, 0x62_2152, 0x81_3F62, 0x00_0000,
];

fn color(i: u16) -> Option<[u8; 3]> {
    let [_, r, g, b] = COLORS.get(usize::from(i))?.to_be_bytes();
    Some([r, g, b])
}

/// 树上的一段：下面几段各到第几个为止，或者最底下写着的内容。
#[derive(Default)]
struct Node {
    below: Vec<(u32, Rc<Node>)>,
    leaf: Vec<u8>,
}

impl Node {
    fn find(&self, path: &[u32]) -> &[u8] {
        let Some((n, rest)) = path.split_first() else {
            return &self.leaf;
        };
        let i = self.below.partition_point(|b| b.0 <= *n);
        self.below.get(i).map_or(&[], |b| b.1.find(rest))
    }

    /// 一段段走过去：从第几个到第几个。
    fn runs(&self) -> impl Iterator<Item = (u32, u32, &Node)> {
        let mut from = 0;
        self.below.iter().map(move |(to, n)| {
            let run = (from, *to, &**n);
            from = *to;
            run
        })
    }
}

struct Open {
    level: usize,
    run: u32,
    node: Node,
    ids: Vec<u16>,
}

/// 正在读的一棵树。
#[derive(Default)]
struct Tree {
    /// 每一层一共有几个，最里面的在前。
    sizes: Vec<u32>,
    open: Vec<Open>,
    ids: Vec<u16>,
    known: HashMap<(u16, usize), (u32, Rc<Node>)>,
    done: Option<Rc<Node>>,
}

impl Tree {
    fn start(b: &[u8], wide: bool) -> Option<Tree> {
        let n = usize::from(u16_at(b, 2)?);
        if !(1..=3).contains(&n) {
            return None;
        }
        let size = |i: usize| match wide {
            true => u32_at(b, 4 + i * 4),
            false => u16_at(b, 4 + i * 2).map(u32::from),
        };
        let sizes: Vec<u32> = (0..n).map(size).collect::<Option<_>>()?;
        Some(Tree {
            open: vec![Open {
                level: n,
                run: 1,
                node: Node::default(),
                ids: Vec::new(),
            }],
            sizes,
            ..Tree::default()
        })
    }

    fn node(&mut self, run: u32) -> Option<()> {
        let level = self.open.last()?.level.checked_sub(1)?;
        self.open.push(Open {
            level,
            run,
            node: Node::default(),
            ids: self.ids.clone(),
        });
        Some(())
    }

    fn leaf(&mut self, b: &[u8]) -> Option<()> {
        self.ids.clear();
        let top = self.open.last_mut().filter(|o| o.level == 0)?;
        top.node.leaf = b.to_vec();
        self.close()
    }

    /// 前面登记过的一段，在这儿再用一次。
    fn again(&mut self, id: u16) -> Option<()> {
        let level = self.open.last()?.level.checked_sub(1)?;
        let (run, node) = self.known.get(&(id, level))?.clone();
        self.add(run, node)
    }

    /// 最里面的一段写完了；上一层要是也满了，跟着写完。
    fn close(&mut self) -> Option<()> {
        let o = self.open.pop()?;
        let node = Rc::new(o.node);
        for id in o.ids {
            (self.known).insert((id, o.level), (o.run, Rc::clone(&node)));
        }
        if self.open.is_empty() {
            self.done = Some(node);
            return Some(());
        }
        self.add(o.run, node)
    }

    fn add(&mut self, run: u32, node: Rc<Node>) -> Option<()> {
        let top = self.open.last_mut()?;
        let end = top.node.below.last().map_or(0, |b| b.0).saturating_add(run);
        top.node.below.push((end, node));
        if end >= *self.sizes.get(top.level.checked_sub(1)?)? {
            self.close()?;
        }
        Some(())
    }

    /// 没写满就换了下一样的，写到哪儿算哪儿。
    fn finish(mut self) -> Option<Rc<Node>> {
        while self.done.is_none() {
            let o = self.open.pop()?;
            let node = Rc::new(o.node);
            match self.open.last_mut() {
                Some(top) => {
                    let end = top
                        .node
                        .below
                        .last()
                        .map_or(0, |b| b.0)
                        .saturating_add(o.run);
                    top.node.below.push((end, node));
                }
                None => self.done = Some(node),
            }
        }
        self.done
    }
}

/// 一行里的数字格式：到第几列为止是哪一种。
type Codes = Vec<(u32, u32)>;

#[derive(Default)]
struct Work {
    version: u16,
    /// 字没写是哪一组时用的。
    group: u8,
    boards: Vec<Board>,
    /// 整张表的数字格式。
    usual: HashMap<usize, u8>,
    codes: HashMap<(usize, u32), Codes>,
    looks: HashMap<u16, Look>,
    names: Vec<String>,
    tree: Option<Tree>,
    /// 97 以后：哪儿用哪种样子、哪种数字格式。
    styled: Option<Rc<Node>>,
    coded: Option<Rc<Node>>,
    section: u16,
    /// 有边框，没读出来。
    lined: bool,
    last: Option<(usize, u32, u32)>,
}

impl Work {
    fn board(&mut self, n: usize) -> &mut Board {
        let n = n.min(MOST_SHEETS);
        if self.boards.len() <= n {
            self.boards.resize_with(n + 1, Board::default);
        }
        &mut self.boards[n]
    }

    fn cell(&mut self, kind: u16, b: &[u8]) -> Option<()> {
        let at = (u32::from(u16_at(b, 0)?), u32::from(*b.get(3)?));
        let sheet = usize::from(*b.get(2)?);
        let body = b.get(4..)?;
        let mut look = Look::default();
        let grammar = match self.version {
            0..=0x1002 => Grammar::Three,
            _ => Grammar::Late,
        };
        let value = match kind {
            0x14 => Value::Error("#VALUE!".into()),
            0x15 => Value::Error("#N/A".into()),
            0x16 => {
                let (first, rest) = body.split_first()?;
                look.across = super::prefix(*first)?;
                phrase(&lmbcs(rest, self.group))
            }
            0x17 => match ten(body) {
                Some(v) => Value::Number(v),
                None => mistake(wrong(body)),
            },
            0x18 => Value::Number(small(i16_at(body, 0)?)),
            0x25 => Value::Number(packed(u32_at(body, 0)?)),
            0x27 => Value::Number(f64_at(body, 0)?),
            _ => {
                let (result, rest) = match kind {
                    0x19 => (ten(body), body.get(10..)?),
                    _ => (f64_at(body, 0), body.get(8..)?),
                };
                let home = Home {
                    sheet: sheet as u32,
                    row: at.0,
                    col: at.1,
                };
                let group = self.group;
                let words = move |b: &[u8]| lmbcs(b, group);
                let text = tokens::text(rest, grammar, home, &words);
                self.last = Some((sheet, at.0, at.1));
                // 十个字节的写明了是哪种错。
                let error = (kind == 0x19 && result.is_none()).then(|| wrong(body));
                let board = self.board(sheet);
                board.formula(at, look, result, text);
                if let (Some(e), Some(c)) = (error, board.cells.get_mut(&at)) {
                    c.1 = mistake(e);
                }
                return Some(());
            }
        };
        self.board(sheet).put(at, look, value);
        Some(())
    }

    /// 样子的记录：里面又分好多种。
    fn style(&mut self, b: &[u8]) -> Option<()> {
        match u16_at(b, 0)? {
            0x36B0 => self.name(usize::from(u16_at(b, 2)?), &lmbcs(b.get(4..)?, self.group)),
            0x0FD2 => {
                let id = u16_at(b, 2)?;
                let look = self.looks.entry(id).or_default();
                look.size = match u16_at(b, 10)? {
                    0xFFFF | 0 => 0,
                    // 单位是 1/32 点，再照字框换成字号，取到半点。
                    n => ((u32::from(n) * 100 / 83 + 16) / 32 * 2).clamp(2, 400) as u16,
                };
                look.ink = color(u16_at(b, 12)?).filter(|c| *c != [0; 3]);
                let face = u16_at(b, 16)? & u16_at(b, 18)?;
                look.bold = face & 1 != 0;
                look.italic = face & 2 != 0;
                look.underline = face & 4 != 0;
                look.strike = face & 0x80 != 0;
                look.across = match u8_at(b, 20)? & 7 {
                    1 => Side::Left,
                    2 => Side::Right,
                    3 => Side::Center,
                    6 => Side::Justify,
                    _ => Side::General,
                };
                look.down = match u8_at(b, 21)? & 7 {
                    1 => 2,
                    2 => 1,
                    _ => 0,
                };
                let (front, back) = (color(u16_at(b, 24)?), color(u16_at(b, 26)?));
                look.fill = match u8_at(b, 28)? {
                    0 => None,
                    1 => front,
                    2 | 0xFF => back,
                    _ => front.zip(back).map(|(f, b)| mix(f, b, 0.3)).or(back),
                }
                .filter(|c| *c != [255; 3]);
            }
            0x0FDC => {
                let name = lmbcs(b.get(10..)?, self.group);
                self.looks.entry(u16_at(b, 2)?).or_default().font = name.trim().into();
            }
            0x07D7 => {
                let sheet = usize::from(u8_at(b, 2)?);
                for e in b.get(4..)?.chunks_exact(8) {
                    let (row, tall) = (u16_at(e, 0)?, u16_at(e, 2)?);
                    if (32..32 * 400).contains(&tall) {
                        let points = f64::from(tall) / 32.0;
                        self.board(sheet).heights.insert(u32::from(row), points);
                    }
                }
            }
            _ => {}
        }
        Some(())
    }

    fn name(&mut self, sheet: usize, name: &str) {
        if sheet < MOST_SHEETS && !name.trim().is_empty() {
            self.board(sheet).name = name.trim().to_owned();
        }
    }

    /// 数字格式：一行一条，或者整张表用同一种。
    fn format(&mut self, b: &[u8]) -> Option<()> {
        let sheet = usize::from(*b.first()?);
        match *b.get(1)? {
            0 => {
                let row = u32::from(u16_at(b, 2)?);
                let (mut at, mut col) = (4, 0u32);
                let mut runs = Codes::new();
                while let Some(v) = u32_at(b, at) {
                    at += 4;
                    let mut n = 1;
                    if v >> 31 != 0
                        && let Some(more) = b.get(at)
                    {
                        n += u32::from(*more);
                        at += 1;
                    }
                    col += n;
                    runs.push((col, v & 0x7FFF_FFFF));
                }
                self.codes.insert((sheet, row), runs);
            }
            1 => {
                self.usual.insert(sheet, *b.get(4)?);
                if u16_at(b, 10).is_some_and(|v| v != 0) {
                    self.board(sheet).hide_zeros = true;
                }
            }
            // 和另一行一样。
            2 => {
                let row = u32::from(u16_at(b, 2)?);
                let from = (usize::from(u16_at(b, 4)?), u32::from(u16_at(b, 6)?));
                if let Some(c) = self.codes.get(&from).cloned() {
                    self.codes.insert((sheet, row), c);
                }
            }
            _ => {}
        }
        Some(())
    }

    /// 一棵树读完了，用在它该用的地方。
    fn planted(&mut self) {
        let Some(tree) = self.tree.take().and_then(Tree::finish) else {
            return;
        };
        match self.section {
            0x284 => self.styled = Some(tree),
            0x293 => self.coded = Some(tree),
            0x294 => self.lined |= tree.runs().any(|s| lined(s.2)),
            0x295 | 0x296 => {
                let across = self.section == 0x295;
                let sheets = self.boards.len() as u32;
                let most = if across { MOST.0 } else { 65_536 };
                for (a, z, sheet) in tree.runs() {
                    let mut sizes = BTreeMap::new();
                    let mut all = None;
                    for (from, to, n) in sheet.runs() {
                        let Some(points) = self.size(&n.leaf) else {
                            continue;
                        };
                        if from == 0 && to >= if across { 256 } else { 8192 } {
                            all = Some(points);
                            continue;
                        }
                        sizes.extend((from..to.min(most)).map(|i| (i, points)));
                    }
                    for s in a..z.min(sheets) {
                        let b = &mut self.boards[s as usize];
                        let (own, usual) = match across {
                            true => (&mut b.widths, &mut b.width),
                            false => (&mut b.heights, &mut b.height),
                        };
                        own.extend(&sizes);
                        *usual = all.or(*usual);
                    }
                }
            }
            _ => {}
        }
    }

    /// 列宽、行高：点；0 是藏起来的。
    fn size(&self, b: &[u8]) -> Option<f64> {
        let flags = u16_at(b, 2)?;
        if flags & 2 != 0 {
            return Some(0.0);
        }
        let n = u32_at(b, 4).filter(|_| flags & 1 != 0)?;
        let n = f64::from(n);
        let points = match self.version {
            0x1005.. => (n * 100.0 + 880.0) / 1740.0,
            _ => (n * 100.0 + 11_264.0) / 22_272.0,
        };
        (1.0..2000.0).contains(&points).then_some(points)
    }

    fn one(&mut self, kind: u16, b: &[u8]) -> Option<()> {
        match kind {
            0x14..=0x19 | 0x25 | 0x27 | 0x28 => self.cell(kind, b)?,
            0x1A => {
                let text = lmbcs(b.get(4..)?, self.group);
                let (sheet, row, col) = self.last?;
                self.board(sheet).answer((row, col), &text);
            }
            0x26 => {
                let at = (u32::from(u16_at(b, 0)?), u32::from(*b.get(3)?));
                let text = b.get(4..)?;
                let text = match text.first() {
                    Some(b'\'' | b'"' | b'^' | b'\\' | b'|' | 0) => &text[1..],
                    _ => text,
                };
                let text = lmbcs(text, self.group);
                self.board(usize::from(b[2])).notes.insert(at, text);
            }
            0x06 => {
                let wide = chars_wide(f64::from(*b.get(4)?));
                self.board(usize::from(b[0])).width = Some(wide);
            }
            // 第二个字节不是 0 的，是另一个窗口里的宽度。
            0x07 if *b.get(1)? == 0 => {
                let board = self.board(usize::from(b[0]));
                for p in b.get(4..)?.chunks_exact(2) {
                    let wide = chars_wide(f64::from(p[1]));
                    board.widths.insert(u32::from(p[0]), wide);
                }
            }
            0x08 if *b.get(1)? == 0 => {
                let board = self.board(usize::from(b[0]));
                for c in b.get(4..)? {
                    board.widths.insert(u32::from(*c), 0.0);
                }
            }
            0x13 => self.format(b)?,
            0x1B => self.style(b)?,
            0x23 if u16_at(b, 0)? == 0x36B0 => {
                self.name(usize::from(u16_at(b, 2)?), &lmbcs(b.get(4..)?, self.group));
            }
            0x204 => self.names.push(lmbcs(b.get(10..)?, self.group)),
            0x282..=0x29A => {
                self.planted();
                self.section = kind;
            }
            0x804 => {
                self.planted();
                self.tree = Tree::start(b, self.version >= 0x1005);
            }
            0x800 => {
                let run = match self.version {
                    0x1005.. => u32_at(b, 0)?,
                    _ => u32::from(u16_at(b, 0)?),
                };
                self.tree.as_mut()?.node(run)?;
            }
            0x801 => self.tree.as_mut()?.leaf(b)?,
            0x802 => self.tree.as_mut()?.ids.push(u16_at(b, 0)?),
            0x803 => self.tree.as_mut()?.again(u16_at(b, 0)?)?,
            _ => {}
        }
        Some(())
    }

    /// 这一格是什么样子。
    fn look(&self, sheet: usize, (row, col): (u32, u32), own: Side) -> Look {
        let path = [sheet as u32, col, row];
        let find = |t: &Option<Rc<Node>>| t.as_ref().map_or(Vec::new(), |t| t.find(&path).to_vec());
        let coded = find(&self.coded);
        let id = u16_at(&coded, 4)
            .filter(|_| u32_at(&coded, 0).is_some_and(|v| v & 0x800 != 0))
            .or_else(|| u16_at(&find(&self.styled), 0));
        let mut look = (id.and_then(|i| self.looks.get(&i)).cloned()).unwrap_or_default();
        // 字前面的记号写着怎么对齐，比样子里写的管用。
        if !matches!(own, Side::General) && matches!(look.across, Side::General) {
            look.across = own;
        }
        let usual = self.usual.get(&sheet).copied().unwrap_or(0x7F);
        let code = u32_at(&coded, 0).or_else(|| {
            let runs = self.codes.get(&(sheet, row))?;
            runs.get(runs.partition_point(|r| r.0 <= col)).map(|r| r.1)
        });
        look.code = code_of(code.map_or(usual, |c| c as u8), usual);
        look
    }

    /// 格子都读完了，样子才齐：放到每一格上。空着但有底色的也要。
    fn dress(&mut self) {
        let mut boards = std::mem::take(&mut self.boards);
        for (s, b) in boards.iter_mut().enumerate() {
            for (at, (look, value)) in &mut b.cells {
                let new = self.look(s, *at, look.across);
                let text = matches!(value, Value::Text(_));
                *look = new;
                if text {
                    look.code.clear();
                }
            }
            let rows = b.cells.last_key_value().map_or(0, |c| c.0.0 + 1);
            let cols = b.cells.keys().map(|k| k.1 + 1).max().unwrap_or(0);
            if self.styled.is_none() || u64::from(rows) * u64::from(cols) > 400_000 {
                continue;
            }
            for at in (0..rows).flat_map(|r| (0..cols).map(move |c| (r, c))) {
                if !b.cells.contains_key(&at) {
                    let look = self.look(s, at, Side::General);
                    if look.fill.is_some() {
                        b.put(at, look, Value::Blank);
                    }
                }
            }
        }
        self.boards = boards;
    }
}

/// 边框的树里写没写东西。
fn lined(n: &Node) -> bool {
    n.leaf.iter().any(|b| *b != 0) || n.below.iter().any(|b| lined(&b.1))
}

/// 十个字节的数写着不是数：是哪种错；空的是没有错，结果是一段字。
fn wrong(b: &[u8]) -> &'static str {
    match b.get(7) {
        Some(0xD0) => "#N/A",
        Some(0xC0) => "#VALUE!",
        _ => "",
    }
}

fn mistake(e: &str) -> Value {
    match e {
        "" => Value::Blank,
        e => Value::Error(e.into()),
    }
}

pub(super) fn read(source: &Arc<Source>, b: &[u8]) -> Result<Read, &'static str> {
    // 这一种每段字都写着编码，不用选。
    crate::coding::note(source, source, "");
    let mut w = Work {
        version: u16_at(b, 4).unwrap_or(0),
        group: match b.get(4 + 16) {
            Some(&g @ 1..=0x13) => g,
            _ => 1,
        },
        section: 0,
        ..Work::default()
    };
    let mut all = Records::new(b, false);
    let mut ended = false;
    for (kind, body) in all.by_ref() {
        // 97 起后面还有别的，照读；早的到这儿就完了。
        if kind == 0x01 && w.version <= 0x1002 {
            ended = true;
            break;
        }
        ended |= kind == 0x01;
        w.one(kind, body);
    }
    w.planted();
    let cut = !ended && (all.cut || all.at < b.len());
    for (i, n) in std::mem::take(&mut w.names).into_iter().enumerate() {
        if w.boards.get(i).is_some_and(|b| b.name.is_empty()) {
            w.name(i, &n);
        }
    }
    w.dress();
    let names: Vec<String> = (w.boards.iter().enumerate())
        .map(|(i, b)| match b.name.as_str() {
            "" => super::super::grid::letters(i as u32),
            n => n.to_owned(),
        })
        .collect();
    let name = |n: u32| match names.get(n as usize) {
        Some(n) => n.clone(),
        None => super::super::grid::letters(n),
    };
    for f in w.boards.iter_mut().flat_map(|b| b.formulas.values_mut()) {
        *f = tokens::named(f, name);
    }
    let mut lacks = Vec::new();
    if w.lined {
        lacks.push(t!("单元格边框未显示").into());
    }
    Ok(Read {
        kind: "Lotus 1-2-3",
        boards: w.boards,
        lacks,
        cut,
    })
}
