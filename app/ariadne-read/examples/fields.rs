//! 隔行的片子逐场补成完整的画面，写成没有文件头的 YUV，用来和别的播放器比。
//!
//! `fields 片子 输出.yuv [最多几幅]`

use std::io::Write;
use std::sync::Arc;

use ariadne_read::fields::Fields;
use specular_core::{CancelToken, Source};
use specular_decode::Frames;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let most = args.get(2).map_or(usize::MAX, |n| n.parse().unwrap());
    let source = Arc::new(Source::open(&args[0]).unwrap());
    let format = specular_decode::Format::Matroska;
    let s = specular_video::session::open(source, format).unwrap();
    let mut f = s.video_frames().unwrap();
    println!("隔行：{}", f.deinterlacing());
    f.set_deinterlace(false);
    let bottom = s.movie().video.as_ref().is_some_and(|v| v.bottom_first);
    let mut f = Fields::new(Box::new(f), bottom);
    let mut out = std::io::BufWriter::new(std::fs::File::create(&args[1]).unwrap());
    let from = std::time::Instant::now();
    let mut n = 0;
    while let Some(r) = f.next_frame(&CancelToken::default()) {
        let r = r.unwrap().raster;
        for p in &r.planes {
            out.write_all(&p.data).unwrap();
        }
        n += 1;
        if n == most {
            break;
        }
    }
    println!(
        "{n} 幅，每幅 {:?}（算上解码和写盘）",
        from.elapsed() / n as u32
    );
}
