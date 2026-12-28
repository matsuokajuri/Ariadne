//! 复制正看着的图片，打开文件所在的文件夹。

use std::borrow::Cow;
use std::panic::{AssertUnwindSafe, catch_unwind};

use specular_decode::{DecodeRequest, Session};

use super::*;
use crate::pixels::Rgba;

/// 最大能复制多少像素，手机拍的一亿零八百万像素放得下：剪贴板里是没有压缩的，再大别的程序也接不住。
const MOST: u64 = 120_000_000;

/// 要复制的画面，在后台取出来。
struct Shot {
    session: Arc<dyn Session>,
    /// 正显示着的一帧：视频、会动的图。
    frame: Option<FrameRef>,
    /// 已经解出来的，就是原来的大小。
    whole: Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>>,
    /// 宽是高的几倍；和像素数对不上，就是像素不是方的。
    ratio: f32,
    turns: u8,
}

impl Shot {
    fn take(self) -> Result<Rgba, String> {
        let r = if let Some(f) = self.frame {
            pixels::shown(&*self.session, f.raster.clone())?
        } else if let Some(p) = self.whole {
            Rgba {
                w: p.width(),
                h: p.height(),
                data: p.as_bytes().to_vec(),
            }
        } else {
            let i = self.session.info();
            if u64::from(i.width) * u64::from(i.height) > MOST {
                return Err(t!("图片过大，无法复制").into());
            }
            let cancel = CancelToken::new();
            let raster = self.session.decode(&DecodeRequest::full(1), &cancel);
            let raster = raster.map_err(|e| ariadne_read::explain(&e))?;
            pixels::shown(&*self.session, raster)?
        };
        Ok(sharp::turned(squared(r, self.ratio), self.turns))
    }
}

/// 像素不是方的，按显示的比例拉开；只拉长，不丢像素。
fn squared(r: Rgba, ratio: f32) -> Rgba {
    let k = ratio * r.h as f32 / r.w as f32;
    if !k.is_finite() || (0.99..1.01).contains(&k) || !(0.05..20.0).contains(&k) {
        return r;
    }
    let (w, h) = if k > 1.0 {
        ((r.w as f32 * k).round() as u32, r.h)
    } else {
        (r.w, (r.h as f32 / k).round() as u32)
    };
    // 新的一格落在原来的哪两格之间。
    let spot = |i: u32, new: u32, old: u32| {
        let at = ((i as f32 + 0.5) * old as f32 / new as f32 - 0.5).clamp(0.0, (old - 1) as f32);
        let a = at as u32;
        (a as usize, (a + 1).min(old - 1) as usize, at - a as f32)
    };
    let across: Vec<_> = (0..w).map(|x| spot(x, w, r.w)).collect();
    let row = r.w as usize * 4;
    let mut data = Vec::with_capacity(w as usize * h as usize * 4);
    for y in 0..h {
        let (top, low, ky) = spot(y, h, r.h);
        for &(left, right, kx) in &across {
            for c in 0..4 {
                let at = |x: usize, y: usize| f32::from(r.data[y * row + x * 4 + c]);
                let mix = |y| at(left, y) * (1.0 - kx) + at(right, y) * kx;
                data.push((mix(top) * (1.0 - ky) + mix(low) * ky + 0.5) as u8);
            }
        }
    }
    Rgba { w, h, data }
}

/// 放进剪贴板；`dry` 是自动检查，不动用户的剪贴板。
fn put(r: Rgba, dry: bool) -> Result<String, String> {
    let size = format!("{} × {}", r.w, r.h);
    if dry {
        let ends = (&r.data[..4], &r.data[r.data.len() - 4..]);
        println!("复制图片 {size}：{:?} … {:?}", ends.0, ends.1);
    } else {
        let image = arboard::ImageData {
            width: r.w as usize,
            height: r.h as usize,
            bytes: Cow::Owned(r.data),
        };
        let done = arboard::Clipboard::new().and_then(|mut c| c.set_image(image));
        done.map_err(|e| {
            eprintln!("剪贴板：{e}");
            match e {
                arboard::Error::ClipboardOccupied => t!("剪贴板正被其他程序占用，请重试"),
                _ => t!("无法复制此图片"),
            }
        })?;
    }
    Ok(ariadne_lang::row(&[t!("已复制图片"), &size], " · "))
}

impl App {
    /// 正看着的能不能当成一张图片复制。
    pub(super) fn is_photo(&self) -> bool {
        self.item.as_ref().is_some_and(|i| match i.desk {
            Desk::Picture | Desk::Scan | Desk::Video | Desk::Flash => true,
            Desk::Map => i.sheet.is_none(),
            _ => false,
        })
    }

    /// 复制整张图片：原来的大小，转过来看的就照转过以后的。
    pub(super) fn copy_picture(&mut self) {
        let Some(i) = self.item.as_ref().filter(|_| self.is_photo()) else {
            return;
        };
        let frame = self.frame.clone().filter(|_| self.playing.is_some());
        let live = self.flash.as_ref().and_then(|f| f.last.clone());
        // 画面还没有出来。
        if self.loading || (i.levels.is_empty() && frame.is_none()) {
            return;
        }
        let shot = Shot {
            session: Arc::clone(&i.session),
            whole: live.or_else(|| i.levels.first().filter(|_| !self.reduced()).cloned()),
            frame,
            ratio: i.size.0 / i.size.1.max(1.0),
            turns: self.turns,
        };
        let dry = self.silent;
        self.toast(t!("正在复制图片…"));
        self.hide_toast(Duration::from_secs(600));
        self.work("ariadne-copy", move || {
            let done = catch_unwind(AssertUnwindSafe(|| shot.take().and_then(|r| put(r, dry))));
            let done = done.unwrap_or_else(|_| Err(t!("无法复制此图片").into()));
            Some(Reply::Said(done.unwrap_or_else(|why| why)))
        });
    }

    /// 打开文件所在的文件夹，选中它。
    pub(super) fn reveal(&mut self) {
        let Some(path) = self.path().cloned() else {
            return self.toast(t!("请先打开文件"));
        };
        self.leave_full();
        let dry = self.silent;
        self.work("ariadne-reveal", move || {
            // 网络盘上问一声有没有，也可能要等。
            let why = if !path.exists() {
                t!("文件不存在或已被移动")
            } else if dry {
                println!("打开所在位置 {}", path.display());
                return None;
            } else if crate::frame::reveal(&path) {
                return None;
            } else {
                t!("无法打开文件所在位置")
            };
            Some(Reply::Said(why.into()))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oblong_pixels_are_stretched() {
        let r = || Rgba {
            w: 2,
            h: 1,
            data: vec![0, 0, 0, 255, 200, 100, 0, 255],
        };
        // 本来就是方的。
        assert_eq!(squared(r(), 2.0).data, r().data);
        let wide = squared(r(), 4.0);
        assert_eq!((wide.w, wide.h), (4, 1));
        let red: Vec<u8> = wide.data.chunks_exact(4).map(|p| p[0]).collect();
        assert_eq!(red, [0, 50, 150, 200]);
        let tall = squared(r(), 1.0);
        assert_eq!((tall.w, tall.h), (2, 2));
        assert_eq!(tall.data[..8], tall.data[8..]);
    }
}
