//! 图元文件（EMF、WMF）：交给 Windows 自己画。
//!
//! 里面记的是一条条 GDI 绘图命令，字体、裁剪、光栅运算都按 Windows 的规矩来，
//! 让 GDI 照着画一遍最准。

use std::io::Read;
use std::sync::Arc;

use rayon::prelude::*;
use specular_core::{CancelToken, Source};
use specular_decode::{Format, Result, Session};

use crate::page::{Image, Pages, Sheet, picture};
use crate::pixels::Rgba;

/// 单独一张图元文件：一页大小照图里写的纸。
struct Drawing {
    size: (f32, f32),
    image: Arc<Image>,
}

impl Pages for Drawing {
    fn shape(&self) -> crate::Shape {
        crate::Shape::Whole
    }
    fn count(&self) -> u32 {
        1
    }
    fn size(&self, _: u32) -> (f32, f32) {
        self.size
    }
    fn draw(&self, _: u32, _: &CancelToken) -> Result<Sheet> {
        let mut s = Sheet::new(self.size);
        s.marks
            .push(picture(&self.image, 0.0, 0.0, self.size.0, self.size.1));
        Ok(s)
    }
}

/// 不是图元文件、或者 Windows 画不出来时返回 `None`，交给别处。
pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let b = mend(unpack(source.bytes())?);
    let format = if b.starts_with(&[1, 0, 0, 0]) {
        Format::Emf
    } else {
        Format::Wmf
    };
    let ((w, h), p) = draw(
        &b,
        |w, h| (w.max(h) * 8.0).clamp(1600.0, 4096.0) as u32,
        false,
    )?;
    let image = Image::from_rgba(p.w, p.h, p.data)?;
    Some(crate::page::session(
        Arc::new(Drawing {
            size: (w as f32, h as f32),
            image: Arc::new(image),
        }),
        Arc::clone(source),
        format,
    ))
}

/// 是不是图元文件（包括压缩过的）；返回解开以后的内容。
pub fn unpack(b: &[u8]) -> Option<Vec<u8>> {
    if b.starts_with(&[0x1F, 0x8B]) {
        let mut head = [0u8; 44];
        flate2::read::GzDecoder::new(b).read_exact(&mut head).ok()?;
        if !is_metafile(&head) {
            return None;
        }
        let mut out = Vec::new();
        flate2::read::GzDecoder::new(b)
            .take(512 << 20)
            .read_to_end(&mut out)
            .ok()?;
        return Some(out);
    }
    is_metafile(b).then(|| b.to_vec())
}

/// 断在半路的图元文件，Windows 一条也不画：留下完整的那些条，补上结尾，把长度改对。
fn mend(mut b: Vec<u8>) -> Vec<u8> {
    if !crate::cut_short(&b) {
        return b;
    }
    let word = |b: &[u8], i: usize| {
        let v = b.get(i..i + 4)?.try_into().ok()?;
        Some(u32::from_le_bytes(v) as usize)
    };
    let put = |b: &mut Vec<u8>, at: usize, v: usize| {
        if let Some(s) = b.get_mut(at..at + 4) {
            s.copy_from_slice(&(v as u32).to_le_bytes());
        }
    };
    if b.get(40..44) == Some(b" EMF") {
        let (mut at, mut count) = (0, 0);
        while let Some(size) = word(&b, at + 4).filter(|s| *s >= 8 && at + s <= b.len()) {
            at += size;
            count += 1;
        }
        b.truncate(at);
        for v in [14u32, 20, 0, 16, 20] {
            b.extend(v.to_le_bytes());
        }
        let len = b.len();
        put(&mut b, 48, len);
        put(&mut b, 52, count + 1);
    } else {
        let start = if b[0] == 0xD7 { 22 } else { 0 };
        let mut at = start + 18;
        while let Some(size) = word(&b, at).filter(|s| *s >= 3 && at + s * 2 <= b.len()) {
            at += size * 2;
        }
        b.truncate(at);
        b.extend([3, 0, 0, 0, 0, 0]);
        let len = (b.len() - start) / 2;
        put(&mut b, start + 6, len);
    }
    b
}

fn is_metafile(b: &[u8]) -> bool {
    let emf = b.starts_with(&[1, 0, 0, 0]) && b.get(40..44) == Some(b" EMF");
    let bare = matches!(b.first(), Some(1 | 2))
        && b.get(1..4) == Some(&[0, 9, 0])
        && matches!(b.get(4..6), Some([0, 1 | 3]));
    emf || b.starts_with(&[0xD7, 0xCD, 0xC6, 0x9A]) || bare
}

/// 画出来：大小（点）和画面。`side` 是最长的边想要多少像素；`clear`：空白的地方要透明。
#[cfg(windows)]
pub fn draw(b: &[u8], side: impl Fn(f64, f64) -> u32, clear: bool) -> Option<((f64, f64), Rgba)> {
    let file = gdi::File::open(b)?;
    let (w, h) = file.size;
    // GDI+ 自己会把边缘画平滑，但慢，画小一些。
    let slow = file.is_plus();
    let side = f64::from(side(w, h).clamp(1, if slow { 2600 } else { 8192 }));
    let k = side / w.max(h);
    let (pw, ph) = (
        (w * k).round().max(1.0) as usize,
        (h * k).round().max(1.0) as usize,
    );
    // 画大几倍再缩回来，边缘就平滑了；太大的少放几倍。
    let more = [4usize, 3, 2]
        .into_iter()
        .find(|n| pw * ph * n * n <= if slow { 6_000_000 } else { 40_000_000 })
        .unwrap_or(1);
    let (bw, bh) = (pw * more, ph * more);
    // 白底、黑底各画一遍，两边的差就是透明的程度。
    let white = file.play(bw, bh, 255)?;
    let black = if clear {
        Some(file.play(bw, bh, 0)?)
    } else {
        None
    };
    let mut data = vec![0u8; pw * ph * 4];
    let count = (more * more) as u32;
    let row = |y: usize, row: &mut [u8]| {
        let lines = |m: &[u8]| -> Vec<u32> {
            // 先一行一行加起来，再横着加：一列要加的几个数在内存里挨着。
            let mut sum = vec![0u32; bw * 4];
            for line in m[y * more * bw * 4..][..more * bw * 4].chunks_exact(bw * 4) {
                for (s, v) in sum.iter_mut().zip(line) {
                    *s += u32::from(*v);
                }
            }
            sum
        };
        let on = |s: &[u32]| {
            s.chunks_exact(4)
                .fold([0u32; 3], |t, v| [t[0] + v[2], t[1] + v[1], t[2] + v[0]])
        };
        let (on_white, on_black) = (lines(&white), black.as_deref().map(lines));
        for (x, px) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let at = x * more * 4..(x + 1) * more * 4;
            let w = on(&on_white[at.clone()]);
            let b = on_black.as_ref().map_or(w, |b| on(&b[at]));
            let gap = (0..3).map(|c| w[c].saturating_sub(b[c])).max();
            let alpha = 255 - (gap.unwrap_or(0) / count).min(255);
            for c in 0..3 {
                px[c] = (b[c] / count * 255)
                    .checked_div(alpha)
                    .unwrap_or(0)
                    .min(255) as u8;
            }
            px[3] = alpha as u8;
        }
    };
    data.par_chunks_exact_mut(pw * 4)
        .enumerate()
        .for_each(|(y, r)| row(y, r));
    Some((
        file.size,
        Rgba {
            w: pw as u32,
            h: ph as u32,
            data,
        },
    ))
}

#[cfg(not(windows))]
pub fn draw(_: &[u8], _: impl Fn(f64, f64) -> u32, _: bool) -> Option<((f64, f64), Rgba)> {
    None
}

#[cfg(windows)]
#[allow(unsafe_code)]
#[allow(
    clippy::multiple_unsafe_ops_per_block,
    reason = "建、画、删是一整套，拆开看不出谁删了谁"
)]
mod gdi {
    use std::sync::OnceLock;

    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::Graphics::GdiPlus::{
        GdipCreateBitmapFromScan0, GdipCreateMetafileFromEmf, GdipDeleteGraphics, GdipDisposeImage,
        GdipDrawImageRectI, GdipGetImageGraphicsContext, GdipSetInterpolationMode, GdiplusStartup,
        GdiplusStartupInput, InterpolationModeHighQualityBicubic, Ok as FINE,
    };

    enum Kind {
        /// 增强的；第二个是有没有 GDI+ 的内容。
        New(HENHMETAFILE, bool),
        /// 16 位时代的，和它的坐标范围。
        Old(HMETAFILE, [i32; 4]),
    }

    pub struct File {
        kind: Kind,
        /// 点。
        pub size: (f64, f64),
    }

    impl File {
        pub fn open(b: &[u8]) -> Option<File> {
            let file = if b.get(40..44) == Some(b" EMF") {
                Self::new(b)
            } else {
                Self::old(b)
            }?;
            let fine = |v: f64| v.is_finite() && v > 0.01 && v < 1e6;
            (fine(file.size.0) && fine(file.size.1)).then_some(file)
        }

        pub fn is_plus(&self) -> bool {
            matches!(self.kind, Kind::New(_, true))
        }

        fn new(b: &[u8]) -> Option<File> {
            // SAFETY: 切片在调用期间有效，GDI 自己抄一份。
            let emf = unsafe { SetEnhMetaFileBits(b) };
            if emf.is_invalid() {
                return None;
            }
            let mut head = ENHMETAHEADER::default();
            // SAFETY: 句柄刚创建成功；写进的是本地变量，大小写对了。
            unsafe {
                GetEnhMetaFileHeader(emf, size_of::<ENHMETAHEADER>() as u32, Some(&raw mut head))
            };
            let (f, k) = (head.rclFrame, 72.0 / 2540.0);
            let size = (
                f64::from(f.right - f.left) * k,
                f64::from(f.bottom - f.top) * k,
            );
            // GDI+ 的内容放在注释里，头一条就标着。
            let plus = b.windows(4).take(4096).any(|w| w == b"EMF+");
            Some(File {
                kind: Kind::New(emf, plus),
                size,
            })
        }

        fn old(b: &[u8]) -> Option<File> {
            let word = |i: usize| {
                b.get(i..i + 2)
                    .map(|v| i32::from(i16::from_le_bytes([v[0], v[1]])))
            };
            let (body, area, size) = if b.starts_with(&[0xD7, 0xCD, 0xC6, 0x9A]) {
                let area = [word(6)?, word(8)?, word(10)?, word(12)?];
                let unit = f64::from(word(14)?.max(1));
                let side = |a: usize| f64::from((area[a + 2] - area[a]).abs().max(1)) / unit * 72.0;
                (b.get(22..)?, area, (side(0), side(1)))
            } else {
                let area = window(b)?;
                // 没写实际大小，只知道长宽的比例。
                let (w, h) = (
                    f64::from((area[2] - area[0]).abs().max(1)),
                    f64::from((area[3] - area[1]).abs().max(1)),
                );
                let k = 480.0 / w.max(h);
                (b, area, (w * k, h * k))
            };
            // SAFETY: 切片在调用期间有效，GDI 自己抄一份。
            let wmf = unsafe { SetMetaFileBitsEx(body) };
            (!wmf.is_invalid()).then_some(File {
                kind: Kind::Old(wmf, area),
                size,
            })
        }

        /// 画在一张纯色的底上，返回 BGRX 像素。
        pub fn play(&self, w: usize, h: usize, back: u8) -> Option<Vec<u8>> {
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    biHeight: -(h as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            // SAFETY: 都是普通的 GDI 调用。位图有 w×h×4 字节，由 `bits` 指着，
            // 在删掉位图以前读写；每个建出来的对象都在这里删掉。
            unsafe {
                let dc = CreateCompatibleDC(None);
                let Ok(map) = CreateDIBSection(
                    Some(dc),
                    &raw const info,
                    DIB_RGB_COLORS,
                    &raw mut bits,
                    None,
                    0,
                ) else {
                    let _ = DeleteDC(dc);
                    return None;
                };
                let old = SelectObject(dc, map.into());
                let mut out = None;
                if !bits.is_null() {
                    let pixels = std::slice::from_raw_parts_mut(bits.cast::<u8>(), w * h * 4);
                    pixels.fill(back);
                    let room = RECT {
                        left: 0,
                        top: 0,
                        right: w as i32,
                        bottom: h as i32,
                    };
                    SetStretchBltMode(dc, HALFTONE);
                    let _ = SetBrushOrgEx(dc, 0, 0, None);
                    match self.kind {
                        Kind::New(emf, plus) => {
                            if !(plus && play_plus(emf, bits.cast(), &room)) {
                                let _ = PlayEnhMetaFile(dc, emf, &raw const room);
                            }
                        }
                        Kind::Old(wmf, [l, t, r, b]) => {
                            SetMapMode(dc, MM_ANISOTROPIC);
                            let _ = SetWindowOrgEx(dc, l, t, None);
                            let _ = SetWindowExtEx(dc, r - l, b - t, None);
                            let _ = SetViewportExtEx(dc, w as i32, h as i32, None);
                            let _ = PlayMetaFile(dc, wmf);
                        }
                    }
                    let _ = GdiFlush();
                    out = Some(std::slice::from_raw_parts(bits.cast::<u8>(), w * h * 4).to_vec());
                }
                SelectObject(dc, old);
                let _ = DeleteObject(map.into());
                let _ = DeleteDC(dc);
                out
            }
        }
    }

    /// 没有写大小的老文件：从头几条命令里找坐标范围。
    fn window(b: &[u8]) -> Option<[i32; 4]> {
        let word = |i: usize| {
            b.get(i..i + 2)
                .map(|v| i32::from(i16::from_le_bytes([v[0], v[1]])))
        };
        let (mut at, mut from, mut size) = (18, (0, 0), None);
        while let (Some(n), Some(f)) = (b.get(at..at + 4), word(at + 4)) {
            let n = u32::from_le_bytes([n[0], n[1], n[2], n[3]]) as usize * 2;
            match f {
                0x020B => from = (word(at + 8)?, word(at + 6)?),
                0x020C => {
                    size = Some((word(at + 8)?, word(at + 6)?));
                    break;
                }
                _ => {}
            }
            if f == 0 || n < 6 {
                break;
            }
            at += n;
        }
        let (w, h) = size.filter(|s| s.0 != 0 && s.1 != 0)?;
        Some([from.0, from.1, from.0 + w, from.1 + h])
    }

    /// 用 GDI+ 直接画进内存里的位图（经过 GDI 的画布要慢很多倍）；画不了返回 `false`。
    ///
    /// # Safety
    /// `bits` 指着 `r.right` × `r.bottom` 个 4 字节的像素，调用期间没有别人读写。
    unsafe fn play_plus(emf: HENHMETAFILE, bits: *mut u8, r: &RECT) -> bool {
        const RGB32: i32 = 0x0002_2009;
        // 启动后第一次写字要登记系统里的全部字体，一两秒；所以只启动一次，不关。
        static READY: OnceLock<bool> = OnceLock::new();
        let ready = READY.get_or_init(|| {
            let input = GdiplusStartupInput {
                GdiplusVersion: 1,
                ..Default::default()
            };
            let mut token = 0;
            // SAFETY: 两个指针都指着本地变量。
            unsafe {
                GdiplusStartup(&raw mut token, &raw const input, std::ptr::null_mut()) == FINE
            }
        });
        if !ready {
            return false;
        }
        // SAFETY: GDI+ 已经启动；图元文件只是借用，不归 GDI+ 删；
        // 建出来的几个对象用完就删，指针都指着本地变量；像素由调用者保证。
        unsafe {
            let (mut file, mut to) = (std::ptr::null_mut(), std::ptr::null_mut());
            let mut done = false;
            if GdipCreateMetafileFromEmf(emf, false, &raw mut file) == FINE {
                let mut map = std::ptr::null_mut();
                if GdipCreateBitmapFromScan0(
                    r.right,
                    r.bottom,
                    r.right * 4,
                    RGB32,
                    Some(bits),
                    &raw mut map,
                ) == FINE
                {
                    if GdipGetImageGraphicsContext(map.cast(), &raw mut to) == FINE {
                        GdipSetInterpolationMode(to, InterpolationModeHighQualityBicubic);
                        done = GdipDrawImageRectI(to, file.cast(), 0, 0, r.right, r.bottom) == FINE;
                        GdipDeleteGraphics(to);
                    }
                    GdipDisposeImage(map.cast());
                }
                GdipDisposeImage(file.cast());
            }
            done
        }
    }

    impl Drop for File {
        fn drop(&mut self) {
            // SAFETY: 句柄是自己建的，只删这一次。
            unsafe {
                let _ = match self.kind {
                    Kind::New(f, _) => DeleteEnhMetaFile(Some(f)),
                    Kind::Old(f, _) => DeleteMetaFile(f),
                };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 一英寸见方的 WMF：左半边涂黑。
    fn half() -> Vec<u8> {
        let mut body: Vec<u16> = vec![];
        let mut put = |f: u16, a: &[u16]| {
            body.extend([a.len() as u16 + 3, 0, f]);
            body.extend(a);
        };
        put(0x020B, &[0, 0]);
        put(0x020C, &[1000, 1000]);
        put(0x02FC, &[0, 0, 0, 0]);
        put(0x012D, &[0]);
        put(0x061D, &[0x0021, 0x00F0, 1000, 500, 0, 0]);
        put(0, &[]);
        let mut o: Vec<u16> = vec![0xCDD7, 0x9AC6, 0, 0, 0, 1000, 1000, 1000, 0, 0];
        o.push(o.iter().fold(0, |s, c| s ^ c));
        o.extend([1, 9, 0x300, body.len() as u16 + 9, 0, 1, 9, 0, 0]);
        o.extend(body);
        o.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    #[test]
    fn paints_what_it_says() {
        let b = half();
        assert_eq!(unpack(&b).as_deref(), Some(&b[..]));
        assert_eq!(unpack(b"\x01\0\0\0 not a metafile"), None);
        if !cfg!(windows) {
            return;
        }
        let ((w, h), p) = draw(&b, |_, _| 40, true).unwrap();
        assert_eq!((w, h, p.w, p.h), (72.0, 72.0, 40, 40));
        let px = |x: usize| &p.data[(20 * 40 + x) * 4..][..4];
        assert_eq!((px(8), px(32)[3]), (&[0, 0, 0, 255][..], 0));
    }
}
