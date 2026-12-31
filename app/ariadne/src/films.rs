//! 看图时底下的一条胶片：同一个文件夹里的图，滚到哪儿才读哪儿的。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, mpsc};

use slint::{ComponentHandle, Image, ModelRc, SharedPixelBuffer, VecModel};
use specular_anim::Waker;
use specular_core::{CancelToken, Source};

use crate::files;
use crate::loader;
use crate::press::Press;
use crate::slots::sync;
use crate::{AppWindow, Film, Side};

/// 一张占多宽，两头留多少（逻辑像素），和 `desks.slint` 里的一致。
const STEP: f32 = 72.0;
const EDGE: f32 = 8.0;
/// 留着多少张小图。
const KEEP: usize = 400;

type Pixels = SharedPixelBuffer<slint::Rgba8Pixel>;

pub struct Films {
    files: Arc<Vec<PathBuf>>,
    press: Press<usize>,
    rx: mpsc::Receiver<(usize, Option<Pixels>)>,
    have: HashMap<usize, Image>,
    /// 正看的是第几张。
    at: usize,
    off: f32,
    cells: Rc<VecModel<Film>>,
    prints: Rc<VecModel<Image>>,
}

impl Films {
    /// `all` 里的图；`own` 是正看着的那个，认不出扩展名也算。
    pub fn new(ui: &AppWindow, all: &[PathBuf], own: &Path, wake: Waker) -> Films {
        let files: Arc<Vec<PathBuf>> = Arc::new(
            all.iter()
                .filter(|p| *p == own || files::is_picture(p))
                .cloned()
                .collect(),
        );
        let (tx, rx) = mpsc::channel();
        let list = Arc::clone(&files);
        let side = (96.0 * ui.window().scale_factor()) as u32;
        let broke = {
            let (tx, wake) = (tx.clone(), Arc::clone(&wake));
            move |i| {
                let _ = tx.send((i, None));
                wake();
            }
        };
        let work = move |i: usize, cancel: &CancelToken| {
            let read = || {
                // 还在网盘上的，不为了一张小图就下载下来。
                if crate::shell::is_away(&list[i]) {
                    return None;
                }
                let s = ariadne_read::open(Arc::new(Source::open(&list[i]).ok()?)).ok()?;
                let r = loader::small(&*s, side, cancel)?;
                Some(SharedPixelBuffer::clone_from_slice(&r.data, r.w, r.h))
            };
            let got = read();
            if !cancel.is_cancelled() {
                let _ = tx.send((i, got));
                wake();
            }
        };
        let press = Press::new("ariadne-film", 3, work, broke);
        let f = Films {
            files,
            press,
            rx,
            have: HashMap::new(),
            at: 0,
            off: 0.0,
            cells: Rc::default(),
            prints: Rc::default(),
        };
        let s = ui.global::<Side>();
        s.set_films(ModelRc::from(Rc::clone(&f.cells)));
        s.set_film_prints(ModelRc::from(Rc::clone(&f.prints)));
        f
    }

    /// 还是这几张，不用重来。
    pub fn same(&self, all: &[PathBuf], own: &Path) -> bool {
        self.files.iter().any(|p| p == own)
            && all
                .iter()
                .filter(|p| *p == own || files::is_picture(p))
                .eq(self.files.iter())
    }

    pub fn path(&self, i: usize) -> Option<&PathBuf> {
        self.files.get(i)
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    /// 这一张的内容变了，小图重新读。
    pub fn stale(&mut self, own: &Path) {
        if let Some(i) = self.files.iter().position(|p| p == own) {
            self.have.remove(&i);
        }
    }

    /// 正看的换了一张：把它挪到中间。
    pub fn show(&mut self, ui: &AppWindow, own: &Path) {
        self.at = self.files.iter().position(|p| p == own).unwrap_or(0);
        let w = ui.get_area_w();
        self.off = EDGE + self.at as f32 * STEP + STEP / 2.0 - w / 2.0;
        self.layout(ui);
    }

    pub fn wheel(&mut self, ui: &AppWindow, d: f32) {
        self.off -= d * 2.0;
        self.layout(ui);
    }

    pub fn take(&mut self) -> bool {
        let mut any = false;
        while let Ok((i, p)) = self.rx.try_recv() {
            any = true;
            // 读不出来的留个空格子，不反复去读。
            self.have
                .insert(i, p.map(crate::loader::image).unwrap_or_default());
        }
        any
    }

    pub fn layout(&mut self, ui: &AppWindow) {
        let w = ui.get_area_w().max(1.0);
        let n = self.files.len();
        let long = 2.0 * EDGE + n as f32 * STEP - (STEP - 64.0);
        self.off = if long <= w {
            // 放得下就摆在中间。
            (long - w) / 2.0
        } else {
            self.off.clamp(0.0, long - w)
        };
        // 两边各多备几张，滑过去时不会露出空的。
        let first = ((self.off - EDGE) / STEP - 3.0).max(0.0) as usize;
        let last = (((self.off + w) / STEP) as usize + 4).min(n);
        let list: Vec<usize> = (first..last).collect();
        // 一张总待在同一个位置上（编号除以位置数的余数），滚动时别的位置都不用动。
        let slots = (w / STEP) as usize + 8;
        let mut cells = vec![Film::default(); slots];
        let mut prints = vec![Image::default(); slots];
        for &i in &list {
            cells[i % slots] = Film {
                x: EDGE + i as f32 * STEP,
                at: i as i32,
                shown: true,
                on: i == self.at,
                name: files::name(&self.files[i]).into(),
            };
            if let Some(p) = self.have.get(&i) {
                prints[i % slots] = p.clone();
            }
        }
        sync(&self.cells, cells);
        sync(&self.prints, prints);
        let side = ui.global::<Side>();
        side.set_film_x(-self.off);
        side.set_film_w(long);

        let mut want: Vec<usize> = list
            .into_iter()
            .filter(|i| !self.have.contains_key(i))
            .collect();
        let middle = ((self.off + w / 2.0) / STEP) as usize;
        want.sort_by_key(|i| i.abs_diff(middle));
        self.press.want(want.into_iter().map(|i| (false, i)));
        if self.have.len() > KEEP {
            self.have.retain(|i, _| i.abs_diff(middle) < KEEP / 3);
        }
    }
}
